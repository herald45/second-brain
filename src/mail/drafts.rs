//! Reply drafts (accounts with the `drafts` service).
//!
//! The mail pass asks the model, in the same call as the sorting, for a short reply to
//! the mails that expect one (`reply`). The text waits in `mail_drafts`, then the evening
//! pass creates it as a draft in the mail's thread in Gmail. Nothing is ever sent: the
//! user edits, sends or deletes the draft in Gmail. Once the draft exists the stored
//! text is erased. Never for watched senders, private categories, automatic mail or
//! the categories listed in `mail.drafts_skip_categories`.

use super::{MAIL_NEWSLETTER, MailboxFor};
use crate::brain::Brain;
use crate::util::{parse_ts, truncate_chars, ts};
use anyhow::Result;
use chrono::{Duration, NaiveDate};
use rusqlite::{Connection, params};

/// Longest reply kept (characters).
const MAX_REPLY: usize = 2000;

/// Senders that do not read answers.
const AUTOMATIC: &[&str] = &[
    "noreply",
    "no-reply",
    "no_reply",
    "donotreply",
    "do-not-reply",
    "nepasrepondre",
    "ne-pas-repondre",
    "mailer-daemon",
];

/// The model's reply, trimmed and bounded (None: empty).
pub fn clean_reply(s: &str) -> Option<String> {
    let s = crate::inference::no_long_dashes(s.trim());
    let s: String = s.chars().filter(|c| *c == '\n' || !c.is_control()).collect();
    (!s.trim().is_empty()).then(|| truncate_chars(s.trim(), MAX_REPLY))
}

/// Should a reply draft be written for this mail?
pub fn wanted(
    brain: &Brain,
    account: &str,
    direction: &str,
    watch: Option<&str>,
    sender: &str,
    category: &str,
) -> bool {
    let cfg = &brain.cfg.mail;
    let addr = super::address(sender);
    brain.cfg.account(account).is_some_and(|a| a.uses("drafts"))
        && direction == "in"
        && watch.is_none()
        && category != MAIL_NEWSLETTER
        && !cfg.is_minimal(category)
        && !cfg.drafts_skip_categories.iter().any(|c| c.eq_ignore_ascii_case(category))
        && !AUTOMATIC.iter().any(|a| addr.contains(a))
}

/// Keep a reply until the evening pass creates it in Gmail. False: one already exists.
pub fn queue(conn: &Connection, brain: &Brain, message_id: i64, account: &str, reply: &str) -> Result<bool> {
    let signature = brain.cfg.mail.signature.trim();
    let body = if signature.is_empty() { reply.to_string() } else { format!("{reply}\n\n{signature}") };
    let n = conn.execute(
        "INSERT OR IGNORE INTO mail_drafts(message_id, account, body, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![message_id, account, body, ts(brain.now())],
    )?;
    Ok(n > 0)
}

#[derive(Debug, Default)]
pub struct PushReport {
    pub created: usize,
    pub failed: usize,
    /// Short reasons, never mail content.
    pub errors: Vec<String>,
}

/// Create the waiting replies as drafts in Gmail (logged in `sb log`). Accounts without
/// a connected mailbox keep theirs for the next pass.
pub fn push_pending<'a>(brain: &Brain, api_for: &MailboxFor<'a>) -> Result<PushReport> {
    let mut rep = PushReport::default();
    let rows: Vec<(i64, i64, String, String, String)> = brain
        .conn
        .prepare(
            "SELECT d.id, d.message_id, d.account, d.body, m.ext_id FROM mail_drafts d
             JOIN messages m ON m.id = d.message_id
             WHERE d.status='pending' AND d.body IS NOT NULL AND m.watch IS NULL ORDER BY d.id",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, message_id, account, body, ext_id) in rows {
        if !brain.cfg.account(&account).is_some_and(|a| a.uses("drafts")) {
            continue;
        }
        let Some(api) = api_for(&account) else { continue };
        match api.create_reply_draft(&ext_id, &body) {
            Ok(draft_id) => {
                let tx = brain.conn.unchecked_transaction()?;
                tx.execute(
                    "UPDATE mail_drafts SET status='created', ext_draft_id=?2, body=NULL, error=NULL, pushed_at=?3
                     WHERE id=?1",
                    params![id, draft_id, ts(brain.now())],
                )?;
                crate::actions::log(
                    &tx,
                    "auto",
                    "mail_draft",
                    &format!("reply draft created in {account} for mail #{message_id} (not sent)"),
                    None,
                )?;
                tx.commit()?;
                rep.created += 1;
            }
            Err(e) => {
                let why = truncate_chars(&format!("{e:#}"), 200);
                brain.conn.execute("UPDATE mail_drafts SET status='failed', error=?2 WHERE id=?1", params![id, why])?;
                rep.failed += 1;
                rep.errors.push(format!("draft for mail #{message_id} ({account}): {why}"));
            }
        }
    }
    Ok(rep)
}

/// A draft of the day, as listed by `sb bye` (subject only).
#[derive(Debug, Clone, PartialEq)]
pub struct DayDraft {
    pub account: String,
    pub subject: String,
    /// Written by Second Brain (else: by you or another tool).
    pub by_app: bool,
}

/// Drafts created on `date`: those of Second Brain, then the others found in the
/// connected mailboxes. Warnings name the mailboxes that could not be read.
pub fn of_day<'a>(brain: &Brain, date: NaiveDate, api_for: &MailboxFor<'a>) -> Result<(Vec<DayDraft>, Vec<String>)> {
    let (start, end) = (brain.day_start(date), brain.day_start(date + Duration::days(1)));
    let mut out = vec![];
    let rows: Vec<(String, String, String)> = brain
        .conn
        .prepare(
            "SELECT d.account, m.subject, d.pushed_at FROM mail_drafts d JOIN messages m ON m.id = d.message_id
             WHERE d.status='created' AND d.pushed_at IS NOT NULL ORDER BY d.pushed_at",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (account, subject, at) in rows {
        if parse_ts(&at).is_ok_and(|t| t >= start && t < end) {
            let subject = if subject.to_lowercase().starts_with("re:") { subject } else { format!("Re: {subject}") };
            out.push(DayDraft { account, subject, by_app: true });
        }
    }
    let mut warnings = vec![];
    for account in super::mail_accounts(brain) {
        let Some(api) = api_for(&account) else { continue };
        match api.drafts_since(start.timestamp_millis()) {
            Ok(list) => {
                for d in list.into_iter().filter(|d| d.created_ms < end.timestamp_millis()) {
                    let subject = truncate_chars(&d.subject, 120);
                    if !out.iter().any(|o| o.account == account && o.subject == subject) {
                        out.push(DayDraft { account: account.clone(), subject, by_app: false });
                    }
                }
            }
            Err(e) => warnings.push(format!("{account}: drafts not read ({})", truncate_chars(&format!("{e:#}"), 120))),
        }
    }
    Ok((out, warnings))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reply_is_bounded_and_keeps_lines() {
        assert_eq!(clean_reply("  \n "), None);
        assert_eq!(clean_reply("Bonjour,\n\nOui.\u{7}").as_deref(), Some("Bonjour,\n\nOui."));
        assert_eq!(clean_reply(&"a".repeat(3000)).unwrap().chars().count(), MAX_REPLY);
    }
}
