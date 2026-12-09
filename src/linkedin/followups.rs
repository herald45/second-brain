//! Follow-ups: keep in touch with your network without prospecting.
//!
//! Each evening pass may propose one person (at most `linkedin.followups_per_week`
//! a rolling week), chosen by rules, without the model, in this order:
//! 1. **event**: a note of the last 14 days names them (met at an event, a call…),
//!    and you have not written to them since;
//! 2. **silence**: you exchanged messages before, none for `linkedin.silence_months`;
//!    the richest exchanges first;
//! 3. **anniversary**: you exchanged before, and you connected on this day (± 3
//!    days) one or more years ago.
//!
//! A person with a reply waiting, or proposed in the last `linkedin.cooldown_days`,
//! is skipped. The message is written at the evening pass, in the batched draft
//! call (`mail::drafts`): ask how their job goes, or share what you are up to.
//! It is never sent by the app: you copy it into LinkedIn.

use super::network::{DraftItem, Followup, Inbox, transcript};
use crate::brain::Brain;
use crate::util::{truncate_chars, ts};
use anyhow::Result;
use chrono::{Datelike, Duration, NaiveDate};
use rusqlite::{OptionalExtension, params};

/// Notes this recent can make an "event" follow-up.
const EVENT_DAYS: i64 = 14;
/// Days around the connection anniversary.
const ANNIVERSARY_SLACK: i64 = 3;
/// Messages of the last conversation given with a follow-up.
const FOLLOWUP_MESSAGES: usize = 4;

struct Candidate {
    id: i64,
    name: String,
    last: Option<String>,
    connected_on: Option<String>,
    exchanged: i64,
}

fn candidates(brain: &Brain, account: &str) -> Result<Vec<Candidate>> {
    let cooldown = ts(brain.now() - Duration::days(brain.cfg.linkedin.cooldown_days));
    let mut st = brain.conn.prepare(
        "SELECT c.id, c.name,
                CASE WHEN COALESCE(c.last_in,'') > COALESCE(c.last_out,'') THEN c.last_in ELSE c.last_out END,
                c.connected_on,
                COALESCE((SELECT SUM(t.messages) FROM linkedin_threads t WHERE t.account=c.account AND t.peer_url=c.url), 0)
         FROM contacts c
         WHERE c.account=?1
           AND NOT EXISTS (SELECT 1 FROM linkedin_followups f WHERE f.contact_id=c.id
                           AND (f.status IN ('pending','ready') OR f.created_at >= ?2))
           AND NOT EXISTS (SELECT 1 FROM linkedin_drafts d JOIN linkedin_threads t ON t.id=d.thread_id
                           WHERE t.account=c.account AND t.peer_url=c.url AND d.status IN ('pending','ready'))
         ORDER BY c.id",
    )?;
    let rows = st
        .query_map(params![account, cooldown], |r| {
            Ok(Candidate {
                id: r.get(0)?,
                name: r.get(1)?,
                last: r.get(2)?,
                connected_on: r.get(3)?,
                exchanged: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// The most recent note of the last days naming `name` (full name, whole words).
fn recent_note(brain: &Brain, name: &str, after: &str) -> Result<Option<(String, String)>> {
    let mut st = brain.conn.prepare(
        "SELECT content, COALESCE(occurred_on, substr(recorded_at, 1, 10)) FROM memories
         WHERE status='active' AND kind IN ('episodic','knowledge','decision','idea')
           AND COALESCE(occurred_on, substr(recorded_at, 1, 10)) >= ?1
           AND instr(lower(content), lower(?2)) > 0
         ORDER BY 2 DESC, id DESC",
    )?;
    let low = name.to_lowercase();
    let mut rows = st.query(params![after, name])?;
    while let Some(r) = rows.next()? {
        let content: String = r.get(0)?;
        let c = content.to_lowercase();
        // Whole words: "Alex Martin" must not match "Alex Martinez".
        let whole = c.match_indices(&low).any(|(i, _)| {
            let before = c[..i].chars().next_back().is_none_or(|ch| !ch.is_alphanumeric());
            let after = c[i + low.len()..].chars().next().is_none_or(|ch| !ch.is_alphanumeric());
            before && after
        });
        if whole {
            return Ok(Some((content, r.get(1)?)));
        }
    }
    Ok(None)
}

/// Years since `connected` if today is within the slack of its anniversary.
fn anniversary(connected: NaiveDate, today: NaiveDate) -> Option<i32> {
    (-ANNIVERSARY_SLACK..=ANNIVERSARY_SLACK).find_map(|d| {
        let day = today + Duration::days(d);
        let years = day.year() - connected.year();
        (years >= 1 && day.month() == connected.month() && day.day() == connected.day()).then_some(years)
    })
}

/// Choose tonight's follow-up, if the week allows one. Returns a short description
/// ("silence, Alex Martin"), never message content.
pub fn pick(brain: &Brain, account: &str) -> Result<Option<String>> {
    let cfg = &brain.cfg.linkedin;
    if cfg.followups_per_week == 0 {
        return Ok(None);
    }
    let now = brain.now();
    let today = brain.today();
    let (this_week, tonight): (i64, i64) = brain.conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(f.created_at >= ?3), 0) FROM linkedin_followups f
         JOIN contacts c ON c.id = f.contact_id
         WHERE c.account=?1 AND f.created_at >= ?2 AND f.status != 'failed'",
        params![account, ts(now - Duration::days(7)), ts(brain.day_start(today))],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if this_week as usize >= cfg.followups_per_week || tonight > 0 {
        return Ok(None);
    }
    let cands = candidates(brain, account)?;
    let event_after = (today - Duration::days(EVENT_DAYS)).to_string();
    let silent_before = ts(now - Duration::days(cfg.silence_months * 30));
    let mut choice: Option<(i64, &str, String, String)> = None;
    // 1. A recent note names them, and no message since.
    for c in &cands {
        if c.name.chars().count() < 5 || !c.name.contains(' ') {
            continue;
        }
        if let Some((note, on)) = recent_note(brain, &c.name, &event_after)?
            && c.last.as_deref().is_none_or(|l| l[..10.min(l.len())] < *on.as_str())
        {
            choice = Some((c.id, "event", truncate_chars(&note, 200), c.name.clone()));
            break;
        }
    }
    // 2. A long silence after real exchanges: the richest first.
    if choice.is_none() {
        let mut silent: Vec<&Candidate> = cands
            .iter()
            .filter(|c| c.exchanged > 0 && c.last.as_deref().is_some_and(|l| l < silent_before.as_str()))
            .collect();
        silent.sort_by(|a, b| b.exchanged.cmp(&a.exchanged).then(b.last.cmp(&a.last)));
        if let Some(c) = silent.first() {
            let last = c.last.as_deref().unwrap_or("");
            choice = Some((c.id, "silence", last[..10.min(last.len())].to_string(), c.name.clone()));
        }
    }
    // 3. The anniversary of the connection, with someone you talked to.
    if choice.is_none() {
        for c in cands.iter().filter(|c| c.exchanged > 0) {
            let Some(d) = c.connected_on.as_deref().and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()) else {
                continue;
            };
            if let Some(years) = anniversary(d, today) {
                choice = Some((c.id, "anniversary", format!("{years} an(s)"), c.name.clone()));
                break;
            }
        }
    }
    let Some((contact, reason, detail, name)) = choice else { return Ok(None) };
    brain.conn.execute(
        "INSERT INTO linkedin_followups(contact_id, reason, detail, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![contact, reason, detail, ts(now)],
    )?;
    Ok(Some(format!("{reason}, {name}")))
}

/// Follow-ups still to be written for this account.
pub fn waiting(brain: &Brain, account: &str) -> Result<i64> {
    Ok(brain.conn.query_row(
        "SELECT COUNT(*) FROM linkedin_followups f JOIN contacts c ON c.id = f.contact_id
         WHERE c.account=?1 AND f.status='pending' AND f.body IS NULL",
        [account],
        |r| r.get(0),
    )?)
}

/// The follow-ups to write, with the last conversation when `inbox` has it, at most `max`.
pub fn items(brain: &Brain, account: &str, inbox: Option<&Inbox>, max: usize) -> Result<Vec<DraftItem>> {
    let rows: Vec<(i64, String, String, String, String, String, String)> = brain
        .conn
        .prepare(
            "SELECT f.id, c.name, c.company, c.position, c.url, f.reason, f.detail
             FROM linkedin_followups f JOIN contacts c ON c.id = f.contact_id
             WHERE c.account=?1 AND f.status='pending' AND f.body IS NULL ORDER BY f.id",
        )?
        .query_map([account], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut out = vec![];
    for (id, name, company, position, url, reason, detail) in rows.into_iter().take(max) {
        let conv: Option<String> = brain
            .conn
            .query_row(
                "SELECT conversation FROM linkedin_threads WHERE account=?1 AND peer_url=?2
                 ORDER BY last_at DESC LIMIT 1",
                params![account, url],
                |r| r.get(0),
            )
            .optional()?;
        let transcript = match (inbox, conv) {
            (Some(ib), Some(c)) => transcript(brain, ib, &c, FOLLOWUP_MESSAGES).unwrap_or_default(),
            _ => String::new(),
        };
        let (notes, _) = crate::retrieval::memory_context(brain, &format!("{name} {company}"), 300)?;
        out.push(DraftItem {
            draft_id: id,
            peer: name,
            company,
            position,
            transcript,
            notes,
            followup: Some(Followup { reason, detail }),
        });
    }
    Ok(out)
}

/// Why a follow-up was proposed, in a few words.
pub fn why(reason: &str, detail: &str, fr: bool) -> String {
    match (reason, fr) {
        ("event", true) => "relance après une note commune".into(),
        ("event", false) => "follow-up after a shared note".into(),
        ("silence", true) => format!("relance, dernier échange le {detail}"),
        ("silence", false) => format!("follow-up, last exchange on {detail}"),
        ("anniversary", true) => format!("relance, connectés depuis {detail}"),
        ("anniversary", false) => format!("follow-up, connected for {}", detail.replace("an(s)", "year(s)")),
        (r, _) => r.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anniversary_within_three_days_and_one_year_at_least() {
        let d = |y, m, dd| NaiveDate::from_ymd_opt(y, m, dd).unwrap();
        assert_eq!(anniversary(d(2023, 12, 11), d(2026, 12, 9)), Some(3));
        assert_eq!(anniversary(d(2023, 12, 20), d(2026, 12, 9)), None);
        assert_eq!(anniversary(d(2026, 12, 9), d(2026, 12, 9)), None, "not this year's connection");
    }
}
