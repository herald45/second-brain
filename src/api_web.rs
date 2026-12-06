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
        .map(|s| json!({"id": s.id, "text": s.describe(), "mail_subject": s.mail_subject, "mail_from": s.mail_sender}))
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
