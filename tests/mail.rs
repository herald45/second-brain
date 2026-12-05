//! Mail ingestion with a fake mailbox and a mock model (no network, no paid call).
//! All addresses and contents are fictitious.

use chrono::{DateTime, TimeZone, Utc};
use second_brain::Brain;
use second_brain::config::{AccountConfig, Config};
use second_brain::inference::{Provider, Request};
use second_brain::mail::gmail::{FakeMail, MailApi, Meta};
use second_brain::mail::{self, SyncReport};
use std::sync::{Arc, Mutex};

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 5, 19, 0, 0).unwrap()
}

fn meta(id: &str, from: &str, subject: &str, labels: &[&str], snippet: &str) -> Meta {
    Meta {
        id: id.into(),
        thread_id: format!("t{id}"),
        from: from.into(),
        to: "Me <me@example.com>".into(),
        subject: subject.into(),
        internal_ms: now().timestamp_millis() - 3_600_000,
        labels: labels.iter().map(|s| s.to_string()).collect(),
        snippet: snippet.into(),
        bulk: false,
    }
}

fn cfg() -> Config {
    let mut c = Config { timezone: "Europe/Paris".into(), ..Default::default() };
    c.calendar.enabled = false;
    c.accounts = vec![AccountConfig { id: "perso".into(), ..Default::default() }];
    c.mail.exclude = vec!["corp.example".into()];
    c.mail.sensitive = vec!["doctor@clinic.example".into()];
    c.mail.projects.insert("school.example".into(), "School".into());
    c
}

/// Mock model: one summary per <mail>, a task for mails asking for a form.
fn provider(prompts: Arc<Mutex<Vec<String>>>) -> Provider {
    Provider::Mock(Arc::new(move |req: &Request| {
        assert_eq!(req.purpose, "mail");
        prompts.lock().unwrap().push(req.prompt.clone());
        let mut mails = vec![];
        let mut items = vec![];
        for line in req.prompt.lines() {
            let Some(rest) = line.strip_prefix("<mail m=\"") else { continue };
            let n: usize = rest.split('"').next().unwrap().parse().unwrap();
            mails.push(serde_json::json!({"m": n, "sum": format!("Summary {n}")}));
            if line.contains("Form") {
                items
                    .push(serde_json::json!({"t":"task","b":n,"title":"Send the form","due":"2026-12-10","firm":true}));
                // Not allowed from mail: dropped.
                items.push(serde_json::json!({"t":"profile","b":n,"key":"x","value":"y"}));
            }
        }
        Ok(serde_json::json!({"mails": mails, "items": items}).to_string())
    }))
}

fn mailbox() -> FakeMail {
    let f = FakeMail::default();
    f.push(
        meta(
            "a1",
            "Teacher <prof@school.example>",
            "Form to return",
            &["INBOX", "CATEGORY_PERSONAL"],
            "Please return the form",
        ),
        "Please return the signed form before Thursday.\n\nOn Mon, someone wrote:\n> old text",
    );
    f.push(meta("a2", "Boss <boss@corp.example>", "Confidential", &["INBOX"], "secret"), "secret plans");
    f.push(meta("a3", "Doctor <doctor@clinic.example>", "Results", &["INBOX"], "your results"), "medical details");
    let mut news = meta("a4", "Shop <news@shop.example>", "Sale", &["INBOX", "CATEGORY_PROMOTIONS"], "-50%");
    news.bulk = true;
    f.push(news, "buy now");
    f.push(meta("a5", "Me <me@example.com>", "Re: party", &["SENT"], "I will bring the cake"), "I will bring the cake");
    f.push(meta("a6", "Friend <f@example.net>", "Draft", &["DRAFT"], ""), "");
    f
}

fn count(brain: &Brain, sql: &str) -> i64 {
    brain.conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn sync_sorts_mail_and_stores_no_body() {
    let d = tempfile::tempdir().unwrap();
    let brain = Brain::open_with(d.path(), cfg(), Provider::None, now()).unwrap();
    let mb = mailbox();
    let r = mail::sync_account(&brain, "perso", &mb).unwrap();
    assert_eq!(
        r,
        SyncReport { fetched: 4, pending: 2, skipped: 1, sensitive: 1, excluded: 1, bootstrap: true, resumed: false }
    );
    // Excluded sender: nothing stored. Draft: ignored.
    assert_eq!(count(&brain, "SELECT count(*) FROM messages"), 4);
    assert_eq!(count(&brain, "SELECT count(*) FROM messages WHERE sender LIKE '%corp.example%'"), 0);
    // Sensitive: no subject, no snippet.
    let (subject, snippet): (String, Option<String>) = brain
        .conn
        .query_row("SELECT subject, snippet FROM messages WHERE ext_id='a3'", [], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    assert_eq!((subject.as_str(), snippet), ("", None));
    // Project rule and direction.
    let proj: Option<String> =
        brain.conn.query_row("SELECT project FROM messages WHERE ext_id='a1'", [], |r| r.get(0)).unwrap();
    assert_eq!(proj.as_deref(), Some("School"));
    let dir: String =
        brain.conn.query_row("SELECT direction FROM messages WHERE ext_id='a5'", [], |r| r.get(0)).unwrap();
    assert_eq!(dir, "out");
    // Bodies are never fetched by the sync.
    assert!(mb.body_calls.borrow().is_empty());

    // Second sync: nothing new, incremental (no bootstrap).
    let r = mail::sync_account(&brain, "perso", &mb).unwrap();
    assert_eq!(r.fetched, 0);
    assert!(!r.bootstrap);
    // One new mail arrives.
    mb.push(meta("a7", "Club <club@example.org>", "Meeting", &["INBOX"], "meeting friday"), "Meeting friday");
    let r = mail::sync_account(&brain, "perso", &mb).unwrap();
    assert_eq!((r.fetched, r.pending, r.bootstrap), (1, 1, false));
    // Expired checkpoint: resumes from the last sync date, already known mail skipped.
    *mb.expired.borrow_mut() = true;
    let r = mail::sync_account(&brain, "perso", &mb).unwrap();
    assert!(r.resumed);
    assert_eq!(r.fetched, 0);
}

#[test]
fn processing_summarizes_and_proposes_tasks() {
    let d = tempfile::tempdir().unwrap();
    let prompts = Arc::new(Mutex::new(vec![]));
    let brain = Brain::open_with(d.path(), cfg(), provider(prompts.clone()), now()).unwrap();
    let mb = mailbox();
    mail::sync_account(&brain, "perso", &mb).unwrap();
    let r = mail::process_pending(&brain, &|_| Some(&mb as &dyn MailApi)).unwrap();
    assert_eq!((r.processed, r.llm_calls, r.pending_left), (2, 1, 0));
    assert_eq!(r.stats.tasks_created, 1);
    assert_eq!(r.rejected.len(), 1, "profile item from mail is refused");

    // Tasks from mail are proposals, never commitments.
    let status: String =
        brain.conn.query_row("SELECT status FROM tasks WHERE title='Send the form'", [], |r| r.get(0)).unwrap();
    assert_eq!(status, "proposed");

    // Only pending mail reached the model; quoted reply stripped; data envelope used.
    let p = prompts.lock().unwrap().join("\n");
    assert!(p.contains("signed form"));
    assert!(!p.contains("old text"));
    assert!(!p.contains("secret plans") && !p.contains("medical details") && !p.contains("buy now"));
    assert!(p.contains("dir=\"out\"") && p.contains("</mail>"));
    assert!(p.contains("\"before Thursday\"=2026-12-09"), "date hints: {p}");

    // Summary stored, snippet erased, bodies fetched once for the model only.
    let (sum, snip): (Option<String>, Option<String>) = brain
        .conn
        .query_row("SELECT summary, snippet FROM messages WHERE ext_id='a1'", [], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    assert_eq!((sum.as_deref(), snip), (Some("Summary 1"), None));
    assert_eq!(mb.body_calls.borrow().len(), 2);

    // Nothing left: a second pass makes no call.
    let r = mail::process_pending(&brain, &|_| Some(&mb as &dyn MailApi)).unwrap();
    assert_eq!(r.llm_calls, 0);
}

#[test]
fn marking_a_sender_sensitive_erases_and_applies_to_future_mail() {
    let d = tempfile::tempdir().unwrap();
    let brain = Brain::open_with(d.path(), cfg(), Provider::None, now()).unwrap();
    let mb = mailbox();
    mail::sync_account(&brain, "perso", &mb).unwrap();
    let id: i64 = brain.conn.query_row("SELECT id FROM messages WHERE ext_id='a1'", [], |r| r.get(0)).unwrap();
    assert_eq!(mail::mark_sensitive(&brain, id, true).unwrap(), 1);
    let (status, subject): (String, String) = brain
        .conn
        .query_row("SELECT status, subject FROM messages WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    assert_eq!((status.as_str(), subject.as_str()), ("sensitive", ""));
    // A later mail from the same sender is sensitive at once.
    mb.push(meta("a8", "Teacher <PROF@school.example>", "Grades", &["INBOX"], "grades"), "grades");
    let r = mail::sync_account(&brain, "perso", &mb).unwrap();
    assert_eq!((r.fetched, r.sensitive), (1, 1));
}

#[test]
fn no_model_leaves_mail_pending() {
    let d = tempfile::tempdir().unwrap();
    let brain = Brain::open_with(d.path(), cfg(), Provider::None, now()).unwrap();
    let mb = mailbox();
    mail::sync_account(&brain, "perso", &mb).unwrap();
    let r = mail::process_pending(&brain, &|_| Some(&mb as &dyn MailApi)).unwrap();
    assert_eq!((r.processed, r.llm_calls, r.pending_left), (0, 0, 2));
    assert!(mb.body_calls.borrow().is_empty());
}
