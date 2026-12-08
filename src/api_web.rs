//! Reads and capture for the web app (`web/`), on top of the same operations as `sb`.
//!
//! Reads: `week` (calendars, routines, sessions, deadlines over 7 days), `mail`
//! (summaries, never bodies), `review` (what waits for the user), `routines`.
//! Capture: one note = one new Markdown file in `vault/journal/inbox/`, named
//! after the note's own id, so a note sent twice (offline queue) is written once.
//! Attachments go next to it in `vault/journal/attachments/<id>/`.

use crate::agendas::{self, propose};
use crate::brain::Brain;
use crate::mail;
use crate::planner;
use crate::util::ts;
use anyhow::{Context, Result, bail, ensure};
use base64::Engine;
use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;

pub type Query = HashMap<String, String>;

/// Largest capture request (text + attachments, base64 included).
pub const MAX_CAPTURE: usize = 16 * 1024 * 1024;
const MAX_ATTACHMENTS: usize = 10;

pub fn read(brain: &Brain, route: &str, query: &Query) -> Result<Option<Value>> {
    Ok(Some(match route {
        "week" => week(brain, query)?,
        "mail" => mail_list(brain, query)?,
        "review" => review(brain)?,
        "routines" => routines(brain)?,
        "today" => crate::api_day::today(brain)?,
        "evening" => crate::api_day::evening(brain)?,
        "objectives" => crate::api_day::objectives(brain)?,
        "knowledge" => match query.get("entity") {
            Some(id) => knowledge_of(brain, id.parse().context("invalid entity id")?)?,
            None => knowledge(brain)?,
        },
        _ => return Ok(None),
    }))
}

fn day(brain: &Brain, query: &Query) -> Result<NaiveDate> {
    match query.get("date") {
        Some(d) => crate::util::parse_date(d).context("invalid date"),
        None => Ok(brain.today()),
    }
}

/// Calendar name of a busy row source ("agenda:perso/Cours" -> "perso/Cours").
fn calendar_of(source: &str) -> String {
    match source.split_once(':') {
        Some(("agenda", c)) => c.to_string(),
        Some(("sbcal", _)) | Some(("block", _)) => "Second Brain".into(),
        _ => source.to_string(),
    }
}

/// Seven days from `date` (default today): events of every calendar, routine
/// blocks, work sessions and due tasks, by start time.
fn week(brain: &Brain, query: &Query) -> Result<Value> {
    let first = day(brain, query)?;
    let days: i64 = query.get("days").and_then(|d| d.parse().ok()).unwrap_or(7).clamp(1, 31);
    let (from, to) = (brain.day_start(first), brain.day_start(first + Duration::days(days)));
    let mut items = vec![];
    let mut st = brain.conn.prepare(
        "SELECT id, source, title, start, end FROM busy WHERE end > ?1 AND start < ?2 AND source != 'declined' ORDER BY start",
    )?;
    let rows: Vec<(i64, String, Option<String>, String, String)> = st
        .query_map([ts(from), ts(to)], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let kinds: HashMap<String, String> =
        brain.cfg.calendars.iter().map(|c| (format!("{}/{}", c.account, c.name), c.kind.clone())).collect();
    for (id, source, title, start, end) in rows {
        let cal = calendar_of(&source);
        items.push(json!({
            "id": format!("b{id}"), "type": "event", "title": title.unwrap_or_else(|| "Occupé".into()),
            "calendar": cal, "kind": kinds.get(&cal).cloned().unwrap_or_else(|| "other".into()),
            "start": start, "end": end,
        }));
    }
    for b in planner::routine_blocks_between(brain, from, to, &["planned", "done"])? {
        let cal = brain.cfg.routine(&b.routine).map(|r| r.calendar.clone()).filter(|c| !c.is_empty());
        items.push(json!({
            "id": format!("r{}", b.id), "type": "routine", "title": b.routine, "status": b.status,
            "calendar": cal.unwrap_or_else(|| "Second Brain".into()), "kind": "routine",
            "start": ts(b.iv.start), "end": ts(b.iv.end),
        }));
    }
    for s in planner::sessions_between(brain, from, to, &["planned", "done", "missed"])? {
        items.push(json!({
            "id": format!("s{}", s.id), "type": "session", "task_id": s.task_id, "status": s.status,
            "title": planner::session_title(brain, s.task_id, &s.iv), "kind": "session",
            "calendar": agendas::push::session_target(brain, s.task_id).map(|(a, n)| format!("{a}/{n}")).unwrap_or_else(|| "Second Brain".into()),
            "start": ts(s.iv.start), "end": ts(s.iv.end),
        }));
    }
    items.sort_by(|a, b| a["start"].as_str().cmp(&b["start"].as_str()));
    let due: Vec<Value> = crate::tasks::open_tasks(brain)?
        .into_iter()
        .filter(|t| t.due.is_some_and(|d| d >= first && d < first + Duration::days(days)))
        .map(|t| json!({"id": t.id, "title": t.title, "due": t.due, "kind": t.kind}))
        .collect();
    let calendars: Vec<Value> = brain
        .cfg
        .calendars
        .iter()
        .map(|c| json!({"name": format!("{}/{}", c.account, c.name), "kind": c.kind, "edit": c.edit}))
        .collect();
    Ok(
        json!({"from": first, "days": days, "timezone": brain.tz.name(), "items": items, "due": due, "calendars": calendars}),
    )
}

fn mail_json(m: &mail::MailRow) -> Value {
    json!({
        "id": m.id, "account": m.account, "direction": m.direction,
        "from": if m.sensitive { String::new() } else { m.sender.clone() },
        "subject": if m.sensitive { String::new() } else { m.subject.clone() },
        "received_at": m.received_at, "status": m.status,
        "summary": if m.sensitive { None } else { m.summary.clone() },
        "category": m.category, "importance": m.importance, "alert": m.alert, "sensitive": m.sensitive,
    })
}

/// Mail of the last `days` (default 7), newest first: headers and summary only.
fn mail_list(brain: &Brain, query: &Query) -> Result<Value> {
    let days: i64 = query.get("days").and_then(|d| d.parse().ok()).unwrap_or(7).clamp(1, 60);
    let f = mail::ListFilter {
        account: query.get("account").map(String::as_str),
        category: query.get("category").map(String::as_str),
        importance: query.get("importance").map(String::as_str),
        ..Default::default()
    };
    let rows = mail::list(brain, brain.now() - Duration::days(days), &f)?;
    let categories = brain.cfg.mail.category_ids();
    let accounts = mail::mail_accounts(brain);
    Ok(json!({"mails": rows.iter().map(mail_json).collect::<Vec<_>>(), "categories": categories, "accounts": accounts}))
}

/// Everything waiting for an answer: doubtful mail, suggestions, calendar proposals, alerts.
fn review(brain: &Brain) -> Result<Value> {
    mail::expire_suggestions(brain)?;
    let doubts = mail::list(
        brain,
        DateTime::<Utc>::MIN_UTC,
        &mail::ListFilter { importance: Some("doubt"), ..Default::default() },
    )?;
    let suggestions: Vec<Value> = mail::suggestions(brain)?
        .into_iter()
        .map(|s| {
            let (kind, title, date, project) = match &s.item {
                crate::memory::Item::Task { title, due, proj, .. } => {
                    ("task", title.clone(), due.clone(), proj.clone())
                }
                crate::memory::Item::Deadline { title, date, proj, .. } => {
                    ("event", title.clone(), Some(date.clone()), proj.clone())
                }
                _ => ("other", s.describe(), None, None),
            };
            json!({"id": s.id, "kind": kind, "title": title, "date": date, "project": project,
                   "text": s.describe(), "mail_subject": s.mail_subject, "mail_from": s.mail_sender})
        })
        .collect();
    let proposals: Vec<Value> = propose::pending(brain)?
        .iter()
        .map(|p| {
            json!({
                "id": p.id, "origin": p.origin, "op": p.op.as_str(), "title": p.title,
                "calendar": p.account.as_ref().zip(p.calendar.as_ref()).map(|(a, c)| format!("{a}/{c}")),
                "start": p.start.map(ts), "end": p.end.map(ts), "old_start": p.old_start, "location": p.location,
                "note": p.note, "mail_subject": p.mail_subject, "text": propose::describe(brain, p),
            })
        })
        .collect();
    let alerts = mail::alert_lines(brain, brain.now() - Duration::days(2))?;
    Ok(json!({
        "doubts": doubts.iter().map(mail_json).collect::<Vec<_>>(),
        "suggestions": suggestions, "proposals": proposals, "alerts": alerts,
    }))
}

fn routines(brain: &Brain) -> Result<Value> {
    let list: Vec<Value> = brain
        .cfg
        .routines
        .iter()
        .map(|r| {
            json!({"name": r.name, "per_day": r.per_day, "per_week": r.per_week, "minutes": r.minutes,
                   "travel_minutes": r.travel_minutes, "calendar": r.calendar, "hours": r.hours})
        })
        .collect();
    Ok(json!({"routines": list}))
}

/// Relations that place an entity under another (child -> parent), by preference.
const PARENT_SQL: &str = "(SELECT l.dst FROM links l JOIN entities p ON p.id = l.dst AND p.status = 'active'
    WHERE l.src = e.id AND l.relation IN ('in_theme','in_area','part_of')
    ORDER BY CASE l.relation WHEN 'in_theme' THEN 0 WHEN 'in_area' THEN 1 ELSE 2 END LIMIT 1)";

/// Everything Second Brain knows, as a tree: areas > themes > projects, and the
/// notions under them. `count`: memories of the entity itself; `total`: with
/// everything under it.
fn knowledge(brain: &Brain) -> Result<Value> {
    let sql = format!(
        "SELECT e.id, e.name, e.kind, e.summary, {PARENT_SQL},
           (SELECT count(*) FROM memory_entities me JOIN memories m ON m.id = me.memory_id
             WHERE me.entity_id = e.id AND m.status = 'active'),
           (SELECT max(coalesce(m.occurred_on, m.recorded_at)) FROM memory_entities me JOIN memories m ON m.id = me.memory_id
             WHERE me.entity_id = e.id AND m.status = 'active'),
           (SELECT count(*) FROM tasks t WHERE t.project_id = e.id AND t.status = 'open')
         FROM entities e WHERE e.status = 'active'"
    );
    type Row = (i64, String, String, Option<String>, Option<i64>, i64, Option<String>, i64);
    let mut st = brain.conn.prepare(&sql)?;
    let rows: Vec<Row> = st
        .query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let parent: HashMap<i64, i64> = rows.iter().filter_map(|r| r.4.map(|p| (r.0, p))).collect();
    let mut total: HashMap<i64, i64> = HashMap::new();
    let mut last: HashMap<i64, String> = HashMap::new();
    for r in &rows {
        // Up the chain (guarded against cycles).
        let mut at = Some(r.0);
        let mut seen = std::collections::HashSet::new();
        while let Some(id) = at.filter(|id| seen.insert(*id)) {
            *total.entry(id).or_default() += r.5;
            if let Some(d) = &r.6
                && last.get(&id).is_none_or(|x| x < d)
            {
                last.insert(id, d.clone());
            }
            at = parent.get(&id).copied();
        }
    }
    // Sensitive themes: one node each, no summary, nothing under them.
    let hidden = crate::taxonomy::sensitive_ids(&brain.conn)?;
    let tops = crate::taxonomy::sensitive_tops(&brain.conn)?;
    let nodes: Vec<Value> = rows
        .iter()
        .filter(|r| !hidden.contains(&r.0) || tops.contains(&r.0))
        .map(|r| {
            let summary = if hidden.contains(&r.0) { None } else { r.3.clone() };
            json!({"id": r.0, "name": r.1, "kind": r.2, "summary": summary, "parent": r.4, "count": r.5,
                   "total": total.get(&r.0).copied().unwrap_or(0), "last": last.get(&r.0), "open_tasks": r.7})
        })
        .collect();
    let memories: i64 =
        brain.conn.query_row("SELECT count(*) FROM memories WHERE status='active'", [], |r| r.get(0))?;
    let recent = memory_rows(brain, None, 12)?;
    Ok(json!({"nodes": nodes, "memories": memories, "recent": recent}))
}

/// Memories (newest first) linked to any of `ids` (all when None), with the names of their entities.
fn memory_rows(brain: &Brain, ids: Option<&[i64]>, limit: i64) -> Result<Vec<Value>> {
    let filter = match ids {
        Some([]) => return Ok(vec![]),
        Some(ids) => format!(
            "AND m.id IN (SELECT memory_id FROM memory_entities WHERE entity_id IN ({}))",
            ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",")
        ),
        None => String::new(),
    };
    let hidden = crate::taxonomy::sensitive_ids(&brain.conn)?;
    let filter = if hidden.is_empty() {
        filter
    } else {
        format!(
            "{filter} AND NOT EXISTS (SELECT 1 FROM memory_entities x WHERE x.memory_id = m.id AND x.entity_id IN ({}))",
            hidden.iter().map(i64::to_string).collect::<Vec<_>>().join(",")
        )
    };
    let sql = format!(
        "SELECT m.id, m.kind, m.content, m.epistemic, coalesce(m.occurred_on, m.recorded_at) AS d,
           (SELECT group_concat(e.name, ' · ') FROM memory_entities me JOIN entities e ON e.id = me.entity_id WHERE me.memory_id = m.id)
         FROM memories m WHERE m.status = 'active' {filter} ORDER BY d DESC, m.id DESC LIMIT ?1"
    );
    let mut st = brain.conn.prepare(&sql)?;
    let out = st
        .query_map([limit], |r| {
            Ok(json!({"id": r.get::<_, i64>(0)?, "kind": r.get::<_, String>(1)?, "content": r.get::<_, String>(2)?,
                      "epistemic": r.get::<_, Option<String>>(3)?, "date": r.get::<_, Option<String>>(4)?,
                      "entities": r.get::<_, Option<String>>(5)?}))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(out)
}

/// One theme (or project, area, notion): what is known about it and everything under it.
pub(crate) fn knowledge_of(brain: &Brain, id: i64) -> Result<Value> {
    let hidden = crate::taxonomy::sensitive_ids(&brain.conn)?;
    let (name, kind, summary): (String, String, Option<String>) = brain
        .conn
        .query_row("SELECT name, kind, summary FROM entities WHERE id=?1 AND status='active'", [id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .context("unknown theme")?;
    // Everything under it, and the notions used in it.
    let mut ids = vec![id];
    let mut i = 0;
    while i < ids.len() && ids.len() < 500 {
        let mut st = brain.conn.prepare(
            "SELECT DISTINCT l.src FROM links l JOIN entities e ON e.id = l.src AND e.status = 'active'
             WHERE l.dst = ?1 AND l.relation IN ('in_theme','in_area','part_of','for_project','used_in')",
        )?;
        let kids: Vec<i64> = st.query_map([ids[i]], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        for k in kids {
            // A sensitive branch is never opened from above.
            if !ids.contains(&k) && !hidden.contains(&k) {
                ids.push(k);
            }
        }
        i += 1;
    }
    let names = |sql: &str| -> Result<Vec<Value>> {
        let mut st = brain.conn.prepare(sql)?;
        let out = st
            .query_map([id], |r| {
                Ok(json!({"id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "kind": r.get::<_, String>(2)?}))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(out)
    };
    let children = names(
        "SELECT DISTINCT e.id, e.name, e.kind FROM links l JOIN entities e ON e.id = l.src AND e.status='active'
         WHERE l.dst = ?1 AND l.relation IN ('in_theme','in_area','part_of','for_project','used_in') ORDER BY e.kind, e.name",
    )?;
    let related = names(
        "SELECT DISTINCT e.id, e.name, e.kind FROM links l JOIN entities e ON e.status='active'
           AND e.id = CASE WHEN l.src = ?1 THEN l.dst ELSE l.src END
         WHERE (l.src = ?1 OR l.dst = ?1) AND l.relation = 'related' ORDER BY e.name",
    )?;
    let parents = names(
        "SELECT DISTINCT e.id, e.name, e.kind FROM links l JOIN entities e ON e.id = l.dst AND e.status='active'
         WHERE l.src = ?1 AND l.relation IN ('in_theme','in_area','part_of','for_project','used_in') ORDER BY e.name",
    )?;
    let list = ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
    let mut st = brain.conn.prepare(&format!(
        "SELECT id, title, due FROM tasks WHERE status = 'open' AND project_id IN ({list}) ORDER BY due IS NULL, due, priority"
    ))?;
    let tasks: Vec<Value> = st
        .query_map([], |r| Ok(json!({"id": r.get::<_, i64>(0)?, "title": r.get::<_, String>(1)?, "due": r.get::<_, Option<String>>(2)?})))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(json!({
        "id": id, "name": name, "kind": kind, "summary": summary, "parents": parents, "children": children,
        "related": related, "tasks": tasks, "memories": memory_rows(brain, Some(&ids), 300)?,
    }))
}

#[derive(Debug, Deserialize)]
pub struct Attachment {
    pub name: String,
    #[serde(default)]
    pub mime: String,
    /// Base64 content.
    pub data: String,
}

#[derive(Debug, Deserialize)]
pub struct Capture {
    /// Made by the client when the note is written (offline queue): a UUID.
    pub id: String,
    #[serde(default)]
    pub text: String,
    /// When the note was written (RFC 3339); default: now.
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
}

fn safe_name(name: &str) -> String {
    // Last part only: no folder, whatever the separator.
    let name = name.rsplit(['/', '\\']).next().unwrap_or("");
    let n: String =
        name.chars().map(|c| if c.is_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' }).collect();
    let n = n.trim_start_matches('.').to_string();
    let n = crate::util::truncate_chars(&n, 80);
    if n.is_empty() { "file".into() } else { n }
}

/// Write a captured note. Returns its vault path and whether it was new.
pub fn capture(brain: &Brain, c: &Capture) -> Result<(String, bool)> {
    ensure!(
        (8..=64).contains(&c.id.len()) && c.id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'),
        "invalid note id"
    );
    ensure!(!c.text.trim().is_empty() || !c.attachments.is_empty(), "empty note");
    ensure!(c.attachments.len() <= MAX_ATTACHMENTS, "at most {MAX_ATTACHMENTS} attachments");
    let at = c
        .created_at
        .as_deref()
        .and_then(|s| crate::util::parse_ts(s).ok())
        .filter(|t| *t <= brain.now() + Duration::minutes(5))
        .unwrap_or_else(|| brain.now());
    let local = brain.local(at);
    let short: String = c.id.chars().filter(|c| *c != '-').take(12).collect();
    let rel = format!("journal/inbox/{}-web-{short}.md", local.format("%Y-%m-%d"));
    let path: PathBuf = brain.vault().join(&rel);
    if path.exists() {
        return Ok((rel, false));
    }
    let mut body = format!("# Note du {}\n\n{}\n", local.format("%d/%m/%Y %H:%M"), c.text.trim());
    if !c.attachments.is_empty() {
        let dir = brain.vault().join("journal/attachments").join(&short);
        std::fs::create_dir_all(&dir)?;
        body.push_str("\nPièces jointes :\n");
        for a in &c.attachments {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(a.data.as_bytes())
                .with_context(|| format!("attachment {}: not base64", a.name))?;
            let name = safe_name(&a.name);
            std::fs::write(dir.join(&name), bytes)?;
            let link = format!("../attachments/{short}/{name}");
            if a.mime.starts_with("image/") {
                body.push_str(&format!("- ![{name}]({link})\n"));
            } else {
                body.push_str(&format!("- [{name}]({link})\n"));
            }
        }
    }
    std::fs::create_dir_all(path.parent().context("no parent")?)?;
    // Written whole then renamed: the watcher never reads half a note.
    crate::util::atomic_write(&path, &body)?;
    crate::actions::log(&brain.conn, "user", "capture", &format!("note {rel} captured from the web app"), None)?;
    Ok((rel, true))
}

/// Parse a capture request body.
pub fn parse_capture(body: &[u8]) -> Result<Capture> {
    if body.len() > MAX_CAPTURE {
        bail!("note too large (at most 16 MB with attachments)");
    }
    Ok(serde_json::from_slice(body)?)
}
