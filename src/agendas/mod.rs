//! Calendars of connected accounts (`[[calendars]]` in config.toml).
//!
//! Each listed calendar is busy time for the planner. With `titles = true` its
//! events (title, times, place; never the description) are kept in `cal_events`
//! over a window around today, re-read at every sync; changes between two syncs
//! (new, moved, renamed, cancelled) go to `cal_changes` for the briefings. With
//! `titles = false` only free/busy is asked: no title is ever read.
//!
//! Writing (calendars with `edit = true` only) goes through proposals the user
//! accepts, the actions log and undo: see `propose`.

pub mod dedup;
pub mod propose;
pub mod push;
pub mod revise;

use crate::brain::Brain;
use crate::calendar::Google;
use crate::config::CalendarSource;
use crate::db::{kv_get, kv_set};
use crate::gcal_admin::fold;
use crate::planner::Iv;
use crate::util::{parse_ts, sha256_hex, ts};
use anyhow::{Context, Result, bail};
use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;
use rusqlite::params;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashMap;

const API: &str = "https://www.googleapis.com/calendar/v3";
/// Days read ahead at least (the planner horizon is used when longer).
const MIN_AHEAD_DAYS: i64 = 42;

/// A calendar of the account, as Google lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct CalInfo {
    pub id: String,
    pub name: String,
    pub primary: bool,
    /// Google access role: owner, writer, reader, freeBusyReader.
    pub access: String,
}

/// One event (an instance, for recurring events).
#[derive(Debug, Clone, PartialEq)]
pub struct Ev {
    pub id: String,
    pub series_id: Option<String>,
    pub title: String,
    pub location: Option<String>,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub all_day: bool,
    /// false when the event is marked "free" in Google.
    pub busy: bool,
    pub cancelled: bool,
    pub updated: Option<String>,
}

pub trait AgendaApi {
    fn calendars(&self) -> Result<Vec<CalInfo>>;
    /// Events overlapping [from, to), recurring ones expanded, cancelled ones left out.
    fn events(&self, cal: &str, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Vec<Ev>>;
    /// One event by id (None: deleted for good).
    fn event(&self, cal: &str, id: &str) -> Result<Option<Ev>>;
    /// Busy intervals only (no title).
    fn busy(&self, cal: &str, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Vec<Iv>>;
    /// Create a timed event; returns its id.
    fn insert(&self, cal: &str, ev: &NewEv) -> Result<String>;
    /// Change the title, times and place of an event.
    fn patch(&self, cal: &str, id: &str, ev: &NewEv) -> Result<()>;
    /// Delete an event (already gone: Ok).
    fn delete(&self, cal: &str, id: &str) -> Result<()>;
}

/// Fields the app writes. The description only says who wrote the event.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NewEv {
    pub title: String,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub location: Option<String>,
    /// Written as an all-day event on this day (start and end then only keep the time
    /// the app has in mind, shown in the title).
    #[serde(default)]
    pub day: Option<NaiveDate>,
}

impl NewEv {
    fn json(&self) -> Value {
        let mut v = match self.day {
            // An all-day event: free, so it never blocks the day for others.
            Some(d) => serde_json::json!({
                "summary": self.title,
                "start": {"date": d.to_string(), "dateTime": null},
                "end": {"date": (d + chrono::Duration::days(1)).to_string(), "dateTime": null},
                "transparency": "transparent",
            }),
            None => serde_json::json!({
                "summary": self.title,
                "start": {"dateTime": ts(self.start), "date": null},
                "end": {"dateTime": ts(self.end), "date": null},
            }),
        };
        v["location"] = self.location.clone().map(Value::from).unwrap_or(Value::Null);
        v
    }
}

/// Read an event of the Google API (None when it has no usable time).
pub fn parse_event(v: &Value, tz: Tz) -> Option<Ev> {
    let point = |k: &str| -> Option<(DateTime<Utc>, bool)> {
        if let Some(t) = v[k]["dateTime"].as_str() {
            return parse_ts(t).ok().map(|t| (t, false));
        }
        let d = NaiveDate::parse_from_str(v[k]["date"].as_str()?, "%Y-%m-%d").ok()?;
        let local = tz.from_local_datetime(&d.and_hms_opt(0, 0, 0)?).earliest()?;
        Some((local.with_timezone(&Utc), true))
    };
    let cancelled = v["status"].as_str() == Some("cancelled");
    let (start, all_day, end) = match (point("start"), point("end")) {
        (Some((s, a)), Some((e, _))) => (s, a, e),
        // Cancelled instances may come without times.
        _ if cancelled => (DateTime::<Utc>::MIN_UTC, false, DateTime::<Utc>::MIN_UTC),
        _ => return None,
    };
    let text = |k: &str| v[k].as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    Some(Ev {
        id: v["id"].as_str()?.to_string(),
        series_id: text("recurringEventId"),
        title: text("summary").unwrap_or_else(|| "(sans titre)".into()),
        location: text("location"),
        start,
        end,
        all_day,
        busy: v["transparency"].as_str() != Some("transparent"),
        cancelled,
        updated: text("updated"),
    })
}

/// Google Calendar API of one account.
pub struct GoogleAgenda {
    pub google: Google,
    pub tz: Tz,
}

fn url(parts: &[&str], query: &[(&str, &str)]) -> Result<String> {
    let mut u = reqwest::Url::parse(API)?;
    u.path_segments_mut().map_err(|_| anyhow::anyhow!("bad url"))?.extend(parts);
    if !query.is_empty() {
        u.query_pairs_mut().extend_pairs(query);
    }
    Ok(u.to_string())
}

impl AgendaApi for GoogleAgenda {
    fn calendars(&self) -> Result<Vec<CalInfo>> {
        let mut out = vec![];
        let mut page: Option<String> = None;
        loop {
            let mut q = vec![("maxResults", "250")];
            if let Some(p) = &page {
                q.push(("pageToken", p));
            }
            let v = self.google.req("GET", &url(&["users", "me", "calendarList"], &q)?, None)?;
            for c in v["items"].as_array().into_iter().flatten() {
                let name = c["summaryOverride"].as_str().or(c["summary"].as_str()).unwrap_or_default();
                out.push(CalInfo {
                    id: c["id"].as_str().unwrap_or_default().to_string(),
                    name: name.to_string(),
                    primary: c["primary"].as_bool().unwrap_or(false),
                    access: c["accessRole"].as_str().unwrap_or_default().to_string(),
                });
            }
            match v["nextPageToken"].as_str() {
                Some(p) => page = Some(p.to_string()),
                None => return Ok(out),
            }
        }
    }

    fn events(&self, cal: &str, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Vec<Ev>> {
        let (from, to) = (ts(from), ts(to));
        let mut out = vec![];
        let mut page: Option<String> = None;
        loop {
            let mut q = vec![
                ("timeMin", from.as_str()),
                ("timeMax", to.as_str()),
                ("singleEvents", "true"),
                ("orderBy", "startTime"),
                ("maxResults", "250"),
            ];
            if let Some(p) = &page {
                q.push(("pageToken", p));
            }
            let v = self.google.req("GET", &url(&["calendars", cal, "events"], &q)?, None)?;
            out.extend(v["items"].as_array().into_iter().flatten().filter_map(|e| parse_event(e, self.tz)));
            match v["nextPageToken"].as_str() {
                Some(p) => page = Some(p.to_string()),
                None => break,
            }
        }
        out.retain(|e| !e.cancelled);
        Ok(out)
    }

    fn event(&self, cal: &str, id: &str) -> Result<Option<Ev>> {
        match self.google.req("GET", &url(&["calendars", cal, "events", id], &[])?, None) {
            Ok(v) => Ok(parse_event(&v, self.tz)),
            Err(e) if e.to_string().contains("404") || e.to_string().contains("410") => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn busy(&self, cal: &str, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Vec<Iv>> {
        let body = serde_json::json!({"timeMin": ts(from), "timeMax": ts(to), "items": [{"id": cal}]});
        let v = self.google.req("POST", &url(&["freeBusy"], &[])?, Some(body))?;
        let c = &v["calendars"][cal];
        if c["errors"].as_array().is_some_and(|e| !e.is_empty()) {
            bail!("free/busy refused for this calendar");
        }
        c["busy"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|b| {
                Ok(Iv {
                    start: parse_ts(b["start"].as_str().unwrap_or_default())?,
                    end: parse_ts(b["end"].as_str().unwrap_or_default())?,
                })
            })
            .collect()
    }

    fn insert(&self, cal: &str, ev: &NewEv) -> Result<String> {
        let mut body = ev.json();
        body["description"] = "Added by Second Brain.".into();
        body["extendedProperties"] = serde_json::json!({"private": {"sb": "1"}});
        let v = self.google.req("POST", &url(&["calendars", cal, "events"], &[])?, Some(body))?;
        Ok(v["id"].as_str().context("no event id")?.to_string())
    }

    fn patch(&self, cal: &str, id: &str, ev: &NewEv) -> Result<()> {
        self.google.req("PATCH", &url(&["calendars", cal, "events", id], &[])?, Some(ev.json()))?;
        Ok(())
    }

    fn delete(&self, cal: &str, id: &str) -> Result<()> {
        match self.google.req("DELETE", &url(&["calendars", cal, "events", id], &[])?, None) {
            Ok(_) => Ok(()),
            Err(e) if e.to_string().contains("404") || e.to_string().contains("410") => Ok(()),
            Err(e) => Err(e),
        }
    }
}

/// In-memory calendars for tests: calendar id -> events.
#[derive(Default)]
pub struct FakeAgenda {
    pub cals: Vec<CalInfo>,
    pub events: RefCell<HashMap<String, Vec<Ev>>>,
    pub fail: bool,
}

impl FakeAgenda {
    pub fn with(cals: &[(&str, &str)]) -> FakeAgenda {
        FakeAgenda {
            cals: cals
                .iter()
                .enumerate()
                .map(|(i, (id, name))| CalInfo {
                    id: id.to_string(),
                    name: name.to_string(),
                    primary: i == 0,
                    access: "owner".into(),
                })
                .collect(),
            ..Default::default()
        }
    }
    pub fn put(&self, cal: &str, ev: Ev) {
        let mut m = self.events.borrow_mut();
        let list = m.entry(cal.to_string()).or_default();
        list.retain(|e| e.id != ev.id);
        list.push(ev);
    }
    pub fn remove(&self, cal: &str, id: &str) {
        if let Some(l) = self.events.borrow_mut().get_mut(cal) {
            l.retain(|e| e.id != id);
        }
    }
}

impl AgendaApi for FakeAgenda {
    fn calendars(&self) -> Result<Vec<CalInfo>> {
        if self.fail {
            bail!("network unreachable");
        }
        Ok(self.cals.clone())
    }
    fn events(&self, cal: &str, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Vec<Ev>> {
        if self.fail {
            bail!("network unreachable");
        }
        let m = self.events.borrow();
        let mut v: Vec<Ev> = m
            .get(cal)
            .into_iter()
            .flatten()
            .filter(|e| !e.cancelled && e.end > from && e.start < to)
            .cloned()
            .collect();
        v.sort_by_key(|e| e.start);
        Ok(v)
    }
    fn event(&self, cal: &str, id: &str) -> Result<Option<Ev>> {
        Ok(self.events.borrow().get(cal).into_iter().flatten().find(|e| e.id == id).cloned())
    }
    fn busy(&self, cal: &str, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Vec<Iv>> {
        Ok(self
            .events(cal, from, to)?
            .into_iter()
            .filter(|e| e.busy)
            .map(|e| Iv { start: e.start, end: e.end })
            .collect())
    }
    fn insert(&self, cal: &str, ev: &NewEv) -> Result<String> {
        if self.fail {
            bail!("network unreachable");
        }
        let n = self.events.borrow().values().map(Vec::len).sum::<usize>() + 1;
        let id = format!("new{n}");
        self.put(
            cal,
            Ev {
                id: id.clone(),
                series_id: None,
                title: ev.title.clone(),
                location: ev.location.clone(),
                start: fake_point(ev).0,
                end: fake_point(ev).1,
                all_day: ev.day.is_some(),
                busy: ev.day.is_none(),
                cancelled: false,
                updated: None,
            },
        );
        Ok(id)
    }
    fn patch(&self, cal: &str, id: &str, ev: &NewEv) -> Result<()> {
        if self.fail {
            bail!("network unreachable");
        }
        let mut m = self.events.borrow_mut();
        let e = m.get_mut(cal).and_then(|l| l.iter_mut().find(|e| e.id == id)).context("404 no such event")?;
        e.title = ev.title.clone();
        (e.start, e.end) = fake_point(ev);
        e.all_day = ev.day.is_some();
        e.location = ev.location.clone();
        Ok(())
    }
    fn delete(&self, cal: &str, id: &str) -> Result<()> {
        if self.fail {
            bail!("network unreachable");
        }
        self.remove(cal, id);
        Ok(())
    }
}

/// As Google gives an event back: an all-day one spans its day (UTC here).
fn fake_point(ev: &NewEv) -> (DateTime<Utc>, DateTime<Utc>) {
    match ev.day {
        Some(d) => {
            let s = d.and_hms_opt(0, 0, 0).unwrap_or_default().and_utc();
            (s, s + chrono::Duration::days(1))
        }
        None => (ev.start, ev.end),
    }
}

/// Gives the calendar API of an account (None: not connected).
pub type AgendaFor<'a> = dyn Fn(&str) -> Option<&'a dyn AgendaApi> + 'a;

#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub account: String,
    pub calendar: String,
    pub event_id: String,
    /// new | moved | renamed | cancelled
    pub change: String,
    pub title: String,
    pub old_start: Option<DateTime<Utc>>,
    pub new_start: Option<DateTime<Utc>>,
}

#[derive(Debug, Default)]
pub struct CalReport {
    pub account: String,
    pub name: String,
    pub events: usize,
    pub busy: usize,
    pub error: Option<String>,
}

#[derive(Debug, Default)]
pub struct SyncReport {
    pub calendars: Vec<CalReport>,
    pub changes: Vec<Change>,
    /// Busy time changed: the plan should be recomputed.
    pub busy_changed: bool,
    /// Duplicate tasks cancelled, suggestions dropped (see `dedup`).
    pub tidied: Vec<String>,
}

/// Accounts with the calendar service and at least one `[[calendars]]` entry.
pub fn agenda_accounts(brain: &Brain) -> Vec<String> {
    brain
        .cfg
        .accounts
        .iter()
        .filter(|a| a.uses("calendar") && brain.cfg.calendars_of(&a.id).next().is_some())
        .map(|a| a.id.clone())
        .collect()
}

/// Calendar APIs of the connected accounts that need one.
pub fn connect_all(brain: &Brain) -> Result<HashMap<String, GoogleAgenda>> {
    let mut out = HashMap::new();
    for id in agenda_accounts(brain) {
        if let Some(google) = crate::accounts::google(brain, &id)? {
            out.insert(id, GoogleAgenda { google, tz: brain.tz });
        }
    }
    Ok(out)
}

/// Busy-table source of a configured calendar.
pub fn source_key(c: &CalendarSource) -> String {
    format!("agenda:{}/{}", c.account, c.name)
}

/// Google id of the configured calendar `name` ("primary" = the main one; names
/// compared without case or accents).
pub fn resolve(cals: &[CalInfo], name: &str) -> Option<String> {
    if name == "primary" {
        return cals.iter().find(|c| c.primary).map(|c| c.id.clone());
    }
    let want = fold(name.trim());
    cals.iter().find(|c| fold(c.name.trim()) == want).map(|c| c.id.clone())
}

/// The window read at each sync: from yesterday to the planner horizon (at least six weeks).
pub fn window(brain: &Brain) -> (DateTime<Utc>, DateTime<Utc>) {
    let today = brain.today();
    let ahead = brain.cfg.schedule.horizon_days.max(MIN_AHEAD_DAYS) + 1;
    (brain.day_start(today - Duration::days(1)), brain.day_start(today + Duration::days(ahead)))
}

/// Read every configured calendar. A calendar that fails is reported and left
/// as it was; the others are still read.
pub fn sync(brain: &Brain, api_for: &AgendaFor) -> Result<SyncReport> {
    let mut rep = SyncReport::default();
    let agent_cal = kv_get(&brain.conn, "gcal_agent_calendar")?;
    let mut lists: HashMap<String, Result<Vec<CalInfo>, String>> = HashMap::new();
    for src in &brain.cfg.calendars {
        let mut cr = CalReport { account: src.account.clone(), name: src.name.clone(), ..Default::default() };
        let res = (|| -> Result<()> {
            let api = api_for(&src.account)
                .with_context(|| format!("account '{}' not connected: sb account auth {}", src.account, src.account))?;
            let list = lists
                .entry(src.account.clone())
                .or_insert_with(|| api.calendars().map_err(|e| format!("{e:#}")))
                .as_ref()
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            let cal_id = resolve(list, &src.name).with_context(|| {
                format!("no calendar named '{}' in account '{}' (see `sb agenda calendars`)", src.name, src.account)
            })?;
            if agent_cal.as_deref() == Some(cal_id.as_str()) {
                bail!(
                    "this is the Second Brain calendar, already read by `sb calendar sync`: remove it from [[calendars]]"
                );
            }
            let (busy, events, changes, moved) = read_one(brain, api, src, &cal_id)?;
            cr.events = events;
            cr.busy = busy.len();
            rep.changes.extend(changes);
            if store_busy(brain, &source_key(src), &busy)? || moved {
                rep.busy_changed = true;
            }
            Ok(())
        })();
        if let Err(e) = res {
            cr.error = Some(format!("{e:#}"));
        }
        rep.calendars.push(cr);
    }
    // Calendars removed from the config no longer count as busy.
    let keep: Vec<String> = brain.cfg.calendars.iter().map(source_key).collect();
    let stale: Vec<String> = brain
        .conn
        .prepare("SELECT DISTINCT source FROM busy WHERE source LIKE 'agenda:%'")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?
        .into_iter()
        .filter(|s| !keep.contains(s))
        .collect();
    for s in stale {
        store_busy(brain, &s, &[])?;
        rep.busy_changed = true;
    }
    rep.tidied = dedup::tidy(brain)?;
    if rep.tidied.iter().any(|l| l.starts_with('#')) {
        rep.busy_changed = true;
    }
    Ok(rep)
}

type Busy = Vec<(Iv, Option<String>)>;

/// Read one calendar: busy intervals, number of events kept, changes since last time.
fn read_one(
    brain: &Brain,
    api: &dyn AgendaApi,
    src: &CalendarSource,
    cal_id: &str,
) -> Result<(Busy, usize, Vec<Change>, bool)> {
    let (from, to) = window(brain);
    if !src.titles {
        let busy = api.busy(cal_id, from, to)?.into_iter().map(|iv| (iv, None)).collect();
        return Ok((busy, 0, vec![], false));
    }
    // The app's own sessions and routine blocks are followed apart: never
    // someone else's busy time, never reported as changes.
    let own = push::own_ids(brain, &src.account, cal_id)?;
    let (ours, events): (Vec<Ev>, Vec<Ev>) =
        api.events(cal_id, from, to)?.into_iter().partition(|e| own.contains(&e.id));
    let moved = push::reconcile(brain, api, &src.account, cal_id, &ours, from, to)?;
    let busy = events
        .iter()
        .filter(|e| e.busy && !e.all_day)
        .map(|e| (Iv { start: e.start, end: e.end }, Some(e.title.clone())))
        .collect();
    let n = events.len();
    let changes = store_events(brain, api, src, cal_id, &events, from, to)?;
    Ok((busy, n, changes, moved))
}

type Stored = (String, String, String, String);

/// Replace the stored events of the window and record what changed. The first
/// read of a calendar records nothing (everything would look new).
fn store_events(
    brain: &Brain,
    api: &dyn AgendaApi,
    src: &CalendarSource,
    cal_id: &str,
    events: &[Ev],
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> Result<Vec<Change>> {
    let seen_key = format!("agenda:seen:{}/{}", src.account, src.name);
    let first = kv_get(&brain.conn, &seen_key)?.is_none();
    let now = ts(brain.now());
    // Stored events of the window: id -> (title, start, end, series).
    let old: HashMap<String, Stored> = brain
        .conn
        .prepare(
            "SELECT event_id, title, start, end, COALESCE(series_id,'') FROM cal_events
             WHERE account=?1 AND cal_id=?2 AND end > ?3 AND start < ?4",
        )?
        .query_map(params![src.account, cal_id, ts(from), ts(to)], |r| {
            Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut changes = vec![];
    let change = |kind: &str, id: &str, title: &str, old: Option<&str>, new: Option<DateTime<Utc>>| Change {
        account: src.account.clone(),
        calendar: src.name.clone(),
        event_id: id.to_string(),
        change: kind.to_string(),
        title: title.to_string(),
        old_start: old.and_then(|s| parse_ts(s).ok()),
        new_start: new,
    };
    for e in events {
        match old.get(&e.id) {
            None => changes.push(change("new", &e.id, &e.title, None, Some(e.start))),
            Some((title, start, end, _)) => {
                if *start != ts(e.start) || *end != ts(e.end) {
                    changes.push(change("moved", &e.id, &e.title, Some(start), Some(e.start)));
                } else if *title != e.title {
                    changes.push(change("renamed", &e.id, &e.title, Some(start), Some(e.start)));
                }
            }
        }
    }
    // Gone from the window: ask Google whether it was cancelled or moved away.
    let now_ids: std::collections::HashSet<&str> = events.iter().map(|e| e.id.as_str()).collect();
    let mut gone = vec![];
    for (id, (title, start, _, _)) in &old {
        if now_ids.contains(id.as_str()) {
            continue;
        }
        gone.push(id.clone());
        match api.event(cal_id, id)? {
            Some(e) if !e.cancelled => changes.push(change("moved", id, &e.title, Some(start), Some(e.start))),
            _ => changes.push(change("cancelled", id, title, Some(start), None)),
        }
    }
    let tx = brain.conn.unchecked_transaction()?;
    for id in &gone {
        tx.execute(
            "DELETE FROM cal_events WHERE account=?1 AND cal_id=?2 AND event_id=?3",
            params![src.account, cal_id, id],
        )?;
    }
    for e in events {
        tx.execute(
            "INSERT INTO cal_events(account, calendar, cal_id, event_id, series_id, title, location, start, end,
                all_day, busy, kind, updated, seen_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)
             ON CONFLICT(account, cal_id, event_id) DO UPDATE SET calendar=excluded.calendar,
                series_id=excluded.series_id, title=excluded.title, location=excluded.location,
                start=excluded.start, end=excluded.end, all_day=excluded.all_day, busy=excluded.busy,
                kind=excluded.kind, updated=excluded.updated, seen_at=excluded.seen_at",
            params![
                src.account,
                src.name,
                cal_id,
                e.id,
                e.series_id,
                e.title,
                e.location,
                ts(e.start),
                ts(e.end),
                e.all_day,
                e.busy,
                src.kind,
                e.updated,
                now
            ],
        )?;
    }
    if first {
        changes.clear();
    }
    for c in &changes {
        tx.execute(
            "INSERT INTO cal_changes(account, calendar, event_id, change, title, old_start, new_start, seen_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                c.account,
                c.calendar,
                c.event_id,
                c.change,
                c.title,
                c.old_start.map(ts),
                c.new_start.map(ts),
                now
            ],
        )?;
    }
    kv_set(&tx, &seen_key, &now)?;
    tx.commit()?;
    Ok(changes)
}

/// Replace the busy rows of one source. True when they changed.
fn store_busy(brain: &Brain, source: &str, busy: &[(Iv, Option<String>)]) -> Result<bool> {
    let fp = sha256_hex(
        &busy
            .iter()
            .map(|(iv, t)| format!("{}|{}|{}", ts(iv.start), ts(iv.end), t.as_deref().unwrap_or("")))
            .collect::<Vec<_>>()
            .join(","),
    );
    let key = format!("busy_fp:{source}");
    if kv_get(&brain.conn, &key)?.as_deref() == Some(fp.as_str()) {
        return Ok(false);
    }
    let tx = brain.conn.unchecked_transaction()?;
    tx.execute("DELETE FROM busy WHERE source=?1", [source])?;
    for (iv, title) in busy {
        tx.execute(
            "INSERT INTO busy(source, start, end, title) VALUES (?1, ?2, ?3, ?4)",
            params![source, ts(iv.start), ts(iv.end), title],
        )?;
    }
    kv_set(&tx, &key, &fp)?;
    tx.commit()?;
    Ok(true)
}

/// A stored event, for listings.
#[derive(Debug, Clone)]
pub struct EventRow {
    pub id: i64,
    pub account: String,
    pub calendar: String,
    pub kind: String,
    pub title: String,
    pub location: Option<String>,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub all_day: bool,
}

/// Stored events overlapping [from, to), by start time.
pub fn events_between(brain: &Brain, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Vec<EventRow>> {
    let mut st = brain.conn.prepare(
        "SELECT id, account, calendar, kind, title, location, start, end, all_day FROM cal_events
         WHERE end > ?1 AND start < ?2 ORDER BY start, calendar",
    )?;
    let rows = st
        .query_map([ts(from), ts(to)], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, bool>(8)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter()
        .map(|(id, account, calendar, kind, title, location, s, e, all_day)| {
            Ok(EventRow {
                id,
                account,
                calendar,
                kind,
                title,
                location,
                start: parse_ts(&s)?,
                end: parse_ts(&e)?,
                all_day,
            })
        })
        .collect()
}

/// Changes recorded since `since`, oldest first.
pub fn changes_since(brain: &Brain, since: DateTime<Utc>) -> Result<Vec<Change>> {
    let mut st = brain.conn.prepare(
        "SELECT account, calendar, event_id, change, title, old_start, new_start FROM cal_changes
         WHERE seen_at >= ?1 ORDER BY id",
    )?;
    let rows = st
        .query_map([ts(since)], |r| {
            Ok(Change {
                account: r.get(0)?,
                calendar: r.get(1)?,
                event_id: r.get(2)?,
                change: r.get(3)?,
                title: r.get(4)?,
                old_start: r.get::<_, Option<String>>(5)?.and_then(|s| parse_ts(&s).ok()),
                new_start: r.get::<_, Option<String>>(6)?.and_then(|s| parse_ts(&s).ok()),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// One line per change, in local time ("moved: Maths (Courses) 10/12 08:00 -> 11/12 14:00").
pub fn change_line(brain: &Brain, c: &Change) -> String {
    let at = |t: Option<DateTime<Utc>>| t.map(|t| brain.local(t).format("%d/%m %H:%M").to_string()).unwrap_or_default();
    match c.change.as_str() {
        "moved" => format!("moved: {} ({}) {} -> {}", c.title, c.calendar, at(c.old_start), at(c.new_start)),
        "cancelled" => format!("cancelled: {} ({}) {}", c.title, c.calendar, at(c.old_start)),
        "renamed" => format!("renamed: {} ({}) {}", c.title, c.calendar, at(c.new_start)),
        _ => format!("new: {} ({}) {}", c.title, c.calendar, at(c.new_start)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_timed_all_day_free_and_cancelled_events() {
        let tz: Tz = "Europe/Paris".parse().unwrap();
        let e = parse_event(
            &json!({"id": "a", "summary": " Maths ", "location": "Room 1", "recurringEventId": "s",
                    "start": {"dateTime": "2026-12-10T08:00:00+01:00"}, "end": {"dateTime": "2026-12-10T10:00:00+01:00"}}),
            tz,
        )
        .unwrap();
        assert_eq!(
            (e.title.as_str(), e.location.as_deref(), e.series_id.as_deref()),
            ("Maths", Some("Room 1"), Some("s"))
        );
        assert_eq!(ts(e.start), "2026-12-10T07:00:00Z");
        assert!(e.busy && !e.all_day && !e.cancelled);
        let d = parse_event(
            &json!({"id": "b", "start": {"date": "2026-12-10"}, "end": {"date": "2026-12-11"}, "transparency": "transparent"}),
            tz,
        )
        .unwrap();
        assert!(d.all_day && !d.busy);
        assert_eq!(d.title, "(sans titre)");
        assert_eq!(ts(d.start), "2026-12-09T23:00:00Z");
        assert!(parse_event(&json!({"id": "c", "status": "cancelled"}), tz).unwrap().cancelled);
        assert!(parse_event(&json!({"id": "d"}), tz).is_none());
    }

    #[test]
    fn resolves_names_without_case_or_accents() {
        let cals = vec![
            CalInfo { id: "me@x".into(), name: "me@x".into(), primary: true, access: "owner".into() },
            CalInfo { id: "c1".into(), name: "Réunions".into(), primary: false, access: "owner".into() },
        ];
        assert_eq!(resolve(&cals, "primary").as_deref(), Some("me@x"));
        assert_eq!(resolve(&cals, "reunions").as_deref(), Some("c1"));
        assert_eq!(resolve(&cals, "Sport"), None);
    }
}
