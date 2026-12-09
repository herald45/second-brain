//! No task for something already in your calendars.
//!
//! An "event-like" task (its title starts with an event word: interview,
//! meeting, defence, workshop… or a dated deadline) that matches an event of
//! your calendars on its day is a duplicate: open tasks are cancelled (logged,
//! undoable with `sb undo`), mail suggestions are dropped. Matching is done by
//! code: same local day, a shared title word (accents and endings forgiven,
//! "entretien" ~ "entretient"), and the same hour when the title gives one.
//! A task whose title starts with the event's own name ("Summit26 in Lyon"
//! for the event "SUMMIT 26") is a duplicate too, whatever its first word.

use crate::actions::{self, TaskSnapshot, Undo};
use crate::brain::Brain;
use crate::gcal_admin::fold;
use crate::util::{parse_ts, ts};
use anyhow::Result;
use chrono::{Duration, NaiveDate, Timelike};
use rusqlite::params;

/// First words of titles that describe an event rather than work to do (folded).
const EVENT_WORDS: &[&str] = &[
    "entretien",
    "interview",
    "reunion",
    "meeting",
    "rendez",
    "rdv",
    "soutenance",
    "defense",
    "atelier",
    "workshop",
    "session",
    "seance",
    "cours",
    "td",
    "tp",
    "examen",
    "exam",
    "epreuve",
    "partiel",
    "final",
    "finale",
    "soiree",
    "conference",
    "webinar",
    "webinaire",
    "call",
    "visio",
    "oral",
    "jury",
    "salon",
    "forum",
    "weekend",
    "week",
    "rencontre",
    "masterclass",
    "hackathon",
    "correction",
    "presentation",
    "point",
    "diner",
    "dejeuner",
    "afterwork",
    "ceremonie",
    "remise",
    "event",
    "evenement",
    "appel",
    "permanence",
];

/// Words that say nothing about which event it is.
const STOP: &[&str] = &[
    "le",
    "la",
    "les",
    "un",
    "une",
    "des",
    "de",
    "du",
    "au",
    "aux",
    "et",
    "ou",
    "a",
    "en",
    "avec",
    "pour",
    "sur",
    "dans",
    "par",
    "chez",
    "mon",
    "ma",
    "mes",
    "son",
    "sa",
    "ses",
    "the",
    "and",
    "of",
    "with",
    "for",
    "on",
    "at",
    "to",
    "in",
    "my",
    "heure",
    "heures",
    "paris",
    "local",
    "obligatoire",
    "presence",
    "disponibilite",
    "requise",
];

/// Significant folded words of a title (hours and bare numbers left out).
fn words(s: &str) -> Vec<String> {
    fold(s)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 2 && !STOP.contains(w) && !is_hour(w) && !w.chars().all(|c| c.is_ascii_digit()))
        .map(str::to_string)
        .collect()
}

/// "19h", "9h30", "21h00".
fn is_hour(w: &str) -> bool {
    hour_of(w).is_some()
}

fn hour_of(w: &str) -> Option<u32> {
    let (h, m) = w.split_once('h')?;
    let ok =
        !h.is_empty() && h.len() <= 2 && h.chars().all(|c| c.is_ascii_digit()) && m.chars().all(|c| c.is_ascii_digit());
    ok.then(|| h.parse().ok()).flatten().filter(|h| *h < 24)
}

fn is_event_word(w: &str) -> bool {
    EVENT_WORDS.iter().any(|e| w == *e || (e.len() >= 4 && w.starts_with(e)))
}

/// The title describes an event (first significant word is an event word).
pub fn event_like(title: &str) -> bool {
    words(title).first().is_some_and(|w| is_event_word(w))
}

/// Same word, forgiving endings: equal, or a common start of 5 letters or more
/// covering most of the longer word ("entretien" ~ "entretient", not "entre").
fn same(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let common = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
    let long = a.chars().count().max(b.chars().count());
    common >= 5 && common * 4 >= long * 3
}

/// Title of the calendar event that already covers `title` on `day`, if any.
pub fn covering_event(brain: &Brain, title: &str, day: NaiveDate) -> Result<Option<String>> {
    let tw = words(title);
    if tw.is_empty() {
        return Ok(None);
    }
    let hour = fold(title).split(|c: char| !c.is_alphanumeric()).find_map(hour_of);
    let (from, to) = (brain.day_start(day), brain.day_start(day + Duration::days(1)));
    let mut st = brain
        .conn
        .prepare("SELECT title, start FROM cal_events WHERE title IS NOT NULL AND start >= ?1 AND start < ?2")?;
    let events: Vec<(String, String)> =
        st.query_map([ts(from), ts(to)], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut strong = None;
    let mut weak = vec![];
    for (ev, start) in events {
        if let (Some(h), Ok(s)) = (hour, parse_ts(&start))
            && brain.local(s).hour() != h
        {
            continue;
        }
        let shared: Vec<&String> = tw.iter().filter(|w| words(&ev).iter().any(|e| same(w, e))).collect();
        if shared.iter().any(|w| !is_event_word(w)) {
            strong = Some(ev);
            break;
        }
        if !shared.is_empty() {
            weak.push(ev);
        }
    }
    // Only an event word in common ("entretien"): accepted when one event of the day has it.
    Ok(strong.or_else(|| (weak.len() == 1).then(|| weak.remove(0))))
}

/// Letters and digits only, folded: "Forum 26" and "forum26" give the same key.
fn compact(s: &str) -> String {
    fold(s).chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Title of an event of `day` whose whole name starts the task title (5 letters or more,
/// so a bare "Cours" or "TD" never matches). "Prepare Summit26" does not start with it.
fn named_event(brain: &Brain, title: &str, day: NaiveDate) -> Result<Option<String>> {
    let key = compact(title);
    let (from, to) = (brain.day_start(day), brain.day_start(day + Duration::days(1)));
    let mut st = brain.conn.prepare("SELECT title FROM cal_events WHERE start >= ?1 AND start < ?2")?;
    let titles: Vec<String> = st.query_map([ts(from), ts(to)], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(titles.into_iter().find(|ev| {
        let name = compact(ev);
        name.chars().count() >= 5 && key.starts_with(&name)
    }))
}

/// Cancel open, dated, event-like tasks that an event of your calendars covers.
/// Returns one line per cancelled task.
pub fn cancel_covered_tasks(brain: &Brain) -> Result<Vec<String>> {
    let today = brain.today();
    let mut st = brain.conn.prepare(
        "SELECT id, title, kind, due FROM tasks WHERE status IN ('open','proposed') AND due IS NOT NULL AND due >= ?1",
    )?;
    let rows: Vec<(i64, String, String, String)> = st
        .query_map([today.to_string()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut out = vec![];
    for (id, title, kind, due) in rows {
        let Some(day) = crate::util::parse_date(&due) else { continue };
        let ev = if kind == "deadline" || event_like(&title) { covering_event(brain, &title, day)? } else { None };
        let Some(ev) = ev.map_or_else(|| named_event(brain, &title, day), |e| Ok(Some(e)))? else { continue };
        let tx = brain.conn.unchecked_transaction()?;
        let snapshot = TaskSnapshot::load(&tx, id)?;
        tx.execute("UPDATE tasks SET status='cancelled', updated_at=?2 WHERE id=?1", params![id, ts(brain.now())])?;
        tx.execute("UPDATE sessions SET status='cancelled' WHERE task_id=?1 AND status='planned'", [id])?;
        let line = format!("#{id} {title}: already in your calendar ({ev})");
        actions::log(&tx, "system", "task_cancelled", &line, Some(Undo::RestoreTask { snapshot }))?;
        tx.commit()?;
        out.push(line);
    }
    Ok(out)
}

/// After the calendars are read: duplicate tasks cancelled, suggestions tidied.
pub fn tidy(brain: &Brain) -> Result<Vec<String>> {
    let mut out = cancel_covered_tasks(brain)?;
    let n = crate::mail::expire_suggestions(brain)?;
    if n > 0 {
        out.push(format!("{n} mail suggestion(s) dropped (past, already in your calendar, or not for you)"));
    }
    Ok(out)
}
