//! Work sessions and routine blocks written in your own calendars: a routine
//! with `calendar = "account/name"`, sessions with `schedule.sessions_calendar`
//! (or `schedule.session_calendars` for their project). Only [[calendars]]
//! entries with `edit = true` are accepted (checked by the config).
//!
//! `push` creates the events of new blocks and deletes those of cancelled ones.
//! `reconcile` (called while reading the calendars) follows what you do in
//! Google: a block moved there keeps its new time; a block deleted there is
//! cancelled and its time stays free. These events never count as someone
//! else's busy time and are never reported as calendar changes.

use super::{AgendaApi, AgendaFor, Ev, NewEv, resolve};
use crate::actions;
use crate::brain::Brain;
use crate::planner::Iv;
use crate::util::{parse_ts, ts};
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use rusqlite::params;
use std::collections::{HashMap, HashSet};

/// (account, calendar name) of a configured calendar reference.
fn target_of(brain: &Brain, r: &str) -> Option<(String, String)> {
    brain.cfg.calendar_ref(r).filter(|c| c.edit).map(|c| (c.account.clone(), c.name.clone()))
}

/// Where the blocks of routine `name` go (None: the Second Brain calendar).
pub fn routine_target(brain: &Brain, name: &str) -> Option<(String, String)> {
    brain.cfg.routine(name).filter(|r| !r.calendar.is_empty()).and_then(|r| target_of(brain, &r.calendar))
}

/// Where the sessions of task `task_id` go (None: the Second Brain calendar).
pub fn session_target(brain: &Brain, task_id: i64) -> Option<(String, String)> {
    let s = &brain.cfg.schedule;
    if !s.session_calendars.is_empty() {
        let project: Option<String> = brain
            .conn
            .query_row(
                "SELECT e.name FROM tasks t JOIN entities e ON e.id = t.project_id WHERE t.id = ?1",
                [task_id],
                |r| r.get(0),
            )
            .ok();
        if let Some(r) = project.and_then(|p| s.session_calendars.get(&p)) {
            return target_of(brain, r);
        }
    }
    (!s.sessions_calendar.is_empty()).then(|| target_of(brain, &s.sessions_calendar)).flatten()
}

#[derive(Debug, Default)]
pub struct PushReport {
    pub created: usize,
    pub removed: usize,
    pub renamed: usize,
    pub errors: Vec<String>,
}

struct Row {
    table: &'static str,
    id: i64,
    iv: Iv,
    status: String,
    gcal_id: Option<String>,
    ext: Option<(String, String, String)>,
    /// routine name or task id
    what: String,
}

fn rows(brain: &Brain, table: &'static str) -> Result<Vec<Row>> {
    let what = if table == "routine_blocks" { "routine" } else { "CAST(task_id AS TEXT)" };
    let sql = format!(
        "SELECT id, start, end, status, gcal_id, ext_account, ext_cal_id, ext_event_id, {what} FROM {table}
         WHERE (status = 'planned' AND end > ?1) OR (status = 'cancelled' AND ext_event_id IS NOT NULL)"
    );
    let mut st = brain.conn.prepare(&sql)?;
    let mut out = vec![];
    let mut q = st.query([ts(brain.now())])?;
    while let Some(r) = q.next()? {
        let ext = match (r.get::<_, Option<String>>(5)?, r.get::<_, Option<String>>(6)?, r.get::<_, Option<String>>(7)?)
        {
            (Some(a), Some(c), Some(e)) => Some((a, c, e)),
            _ => None,
        };
        out.push(Row {
            table,
            id: r.get(0)?,
            iv: Iv { start: parse_ts(&r.get::<_, String>(1)?)?, end: parse_ts(&r.get::<_, String>(2)?)? },
            status: r.get(3)?,
            gcal_id: r.get(4)?,
            ext,
            what: r.get(8)?,
        });
    }
    Ok(out)
}

/// Create the events of new blocks, delete those of cancelled ones.
pub fn push(brain: &Brain, api_for: &AgendaFor) -> Result<PushReport> {
    let mut rep = PushReport::default();
    let now = brain.now();
    let mut cal_ids: HashMap<(String, String), Result<String, String>> = HashMap::new();
    for table in ["routine_blocks", "sessions"] {
        for r in rows(brain, table)? {
            let res = (|| -> Result<bool> {
                if r.status == "cancelled" {
                    let (a, c, e) = r.ext.clone().context("no event")?;
                    let api = api_for(&a).with_context(|| format!("account '{a}' not connected"))?;
                    api.delete(&c, &e)?;
                    let sql = format!("UPDATE {} SET ext_event_id = NULL WHERE id = ?1", r.table);
                    brain.conn.execute(&sql, [r.id])?;
                    rep.removed += 1;
                    return Ok(true);
                }
                // A session already written keeps its title and form in step (task renamed,
                // prefix changed, `sessions_all_day` switched).
                if let (Some((a, c, e)), "sessions") = (&r.ext, r.table)
                    && r.iv.end > now
                {
                    let want = session_ev(brain, r.what.parse()?, &r.iv);
                    let api = api_for(a).with_context(|| format!("account '{a}' not connected"))?;
                    if let Some(ev) = api
                        .event(c, e)?
                        .filter(|x| !x.cancelled && (x.title != want.title || x.all_day != want.day.is_some()))
                    {
                        api.patch(c, e, &NewEv { location: ev.location, ..want })?;
                        rep.renamed += 1;
                        return Ok(true);
                    }
                    return Ok(false);
                }
                // A block under way is still written (it may have just left Second Brain).
                if r.ext.is_some() || r.gcal_id.is_some() || r.iv.end <= now {
                    return Ok(false);
                }
                let (target, ev) = if r.table == "routine_blocks" {
                    let ev =
                        NewEv { title: r.what.clone(), start: r.iv.start, end: r.iv.end, location: None, day: None };
                    (routine_target(brain, &r.what), ev)
                } else {
                    let tid: i64 = r.what.parse()?;
                    (session_target(brain, tid), session_ev(brain, tid, &r.iv))
                };
                let Some((account, name)) = target else { return Ok(false) };
                let api = api_for(&account).with_context(|| format!("account '{account}' not connected"))?;
                let cal_id = cal_ids
                    .entry((account.clone(), name.clone()))
                    .or_insert_with(|| {
                        api.calendars()
                            .map_err(|e| format!("{e:#}"))
                            .and_then(|l| resolve(&l, &name).ok_or(format!("no calendar named '{name}'")))
                    })
                    .clone()
                    .map_err(|e| anyhow::anyhow!("{account}/{name}: {e}"))?;
                let id = api.insert(&cal_id, &ev)?;
                let sql = format!("UPDATE {} SET ext_account=?2, ext_cal_id=?3, ext_event_id=?4 WHERE id=?1", r.table);
                brain.conn.execute(&sql, params![r.id, account, cal_id, id])?;
                rep.created += 1;
                Ok(true)
            })();
            if let Err(e) = res {
                rep.errors.push(format!("{} #{}: {e:#}", r.table, r.id));
            }
        }
    }
    if rep.created + rep.removed + rep.renamed > 0 {
        actions::log(
            &brain.conn,
            "system",
            "calendar_push",
            &format!(
                "{} event(s) created, {} renamed, {} removed in your calendars",
                rep.created, rep.renamed, rep.removed
            ),
            None,
        )?;
    }
    Ok(rep)
}

/// The event of a work session: timed, or all day with the time in the title
/// (`schedule.sessions_all_day`).
pub fn session_ev(brain: &Brain, task_id: i64, iv: &Iv) -> NewEv {
    let title = crate::planner::session_title(brain, task_id, iv);
    if !brain.cfg.schedule.sessions_all_day {
        return NewEv { title, start: iv.start, end: iv.end, location: None, day: None };
    }
    let (s, e) = (iv.start.with_timezone(&brain.tz), iv.end.with_timezone(&brain.tz));
    NewEv {
        title: format!("{}-{} · {title}", s.format("%H:%M"), e.format("%H:%M")),
        start: iv.start,
        end: iv.end,
        location: None,
        day: Some(s.date_naive()),
    }
}

/// (account, calendar id, event id, task id) of a planned session.
type SessionExt = (Option<String>, Option<String>, Option<String>, i64);

/// Move a planned session, its event in your calendar too: otherwise the next read
/// of the calendar (`reconcile`) takes the old time back as your own edit.
pub fn move_session(
    brain: &Brain,
    api_for: &AgendaFor,
    id: i64,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
) -> Result<String> {
    let ext: Option<SessionExt> = brain
        .conn
        .query_row(
            "SELECT ext_account, ext_cal_id, ext_event_id, task_id FROM sessions WHERE id=?1 AND status='planned'",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .ok();
    if let Some((Some(a), Some(c), Some(e), tid)) = ext {
        anyhow::ensure!(end > start, "the end time is before the start");
        let api = api_for(&a).with_context(|| format!("account '{a}' not connected: session #{id} not moved"))?;
        let want = session_ev(brain, tid, &Iv { start, end });
        let location = api.event(&c, &e)?.and_then(|x| x.location);
        api.patch(&c, &e, &NewEv { location, ..want })?;
    }
    crate::planner::move_session(brain, id, start, end)
}

/// Ids of the events the app wrote in this calendar (any status).
pub fn own_ids(brain: &Brain, account: &str, cal_id: &str) -> Result<HashSet<String>> {
    let mut out = HashSet::new();
    for table in ["routine_blocks", "sessions"] {
        let sql = format!(
            "SELECT ext_event_id FROM {table} WHERE ext_account=?1 AND ext_cal_id=?2 AND ext_event_id IS NOT NULL"
        );
        let mut st = brain.conn.prepare(&sql)?;
        let ids = st.query_map([account, cal_id], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        out.extend(ids);
    }
    Ok(out)
}

/// Follow the user's edits of the app's events in this calendar (`ours`: those
/// read in the window). True when a block moved or was removed.
pub fn reconcile(
    brain: &Brain,
    api: &dyn AgendaApi,
    account: &str,
    cal_id: &str,
    ours: &[Ev],
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> Result<bool> {
    let mut changed = false;
    for table in ["routine_blocks", "sessions"] {
        let sql = format!(
            "SELECT id, start, end, ext_event_id FROM {table} WHERE status='planned' AND ext_account=?1 AND ext_cal_id=?2
             AND ext_event_id IS NOT NULL AND end > ?3 AND start < ?4"
        );
        let mut st = brain.conn.prepare(&sql)?;
        let rows: Vec<(i64, String, String, String)> = st
            .query_map(params![account, cal_id, ts(from), ts(to)], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let label = if table == "sessions" { "session" } else { "routine block" };
        for (id, s, e, eid) in rows {
            let now_ev = match ours.iter().find(|x| x.id == eid) {
                Some(x) => Some(x.clone()),
                None => api.event(cal_id, &eid)?.filter(|x| !x.cancelled),
            };
            // An all-day session moved to another day keeps its planned time on that day.
            let now_ev = match now_ev {
                Some(mut x) if x.all_day => {
                    let (old_s, old_e) = (parse_ts(&s)?, parse_ts(&e)?);
                    let shift =
                        x.start.with_timezone(&brain.tz).date_naive() - old_s.with_timezone(&brain.tz).date_naive();
                    x.start = old_s + shift;
                    x.end = old_e + shift;
                    Some(x)
                }
                other => other,
            };
            match now_ev {
                Some(x) if ts(x.start) != s || ts(x.end) != e => {
                    let sql = format!("UPDATE {table} SET start=?2, end=?3 WHERE id=?1");
                    brain.conn.execute(&sql, params![id, ts(x.start), ts(x.end)])?;
                    let iv = Iv { start: x.start, end: x.end };
                    let msg = format!("{label} #{id} moved to {}", crate::planner::fmt_iv(brain, &iv));
                    actions::log(&brain.conn, "user", "moved_in_calendar", &msg, None)?;
                    changed = true;
                }
                Some(_) => {}
                None => {
                    let sql = format!("UPDATE {table} SET status='cancelled', ext_event_id=NULL WHERE id=?1");
                    brain.conn.execute(&sql, [id])?;
                    brain.conn.execute(
                        "INSERT INTO busy(source, start, end, title) VALUES ('declined', ?1, ?2, ?3)",
                        params![s, e, format!("declined {label}")],
                    )?;
                    let msg = format!("{label} #{id} deleted in Google Calendar");
                    actions::log(&brain.conn, "user", "removed_in_calendar", &msg, None)?;
                    changed = true;
                }
            }
        }
    }
    Ok(changed)
}
