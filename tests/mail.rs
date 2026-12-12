//! Mail sorting with a fake mailbox and a mock model (no network, no paid call).
//! All addresses, names and contents are fictitious.

use chrono::{DateTime, TimeZone, Utc};
use second_brain::Brain;
use second_brain::config::{AccountConfig, Config, MailCategory, MailRule, MailWatch};
use second_brain::inference::{Provider, Request};
use second_brain::mail::gmail::{FakeMail, MailApi, Meta};
use second_brain::mail::{self, Scope};
use std::sync::{Arc, Mutex};

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 5, 19, 0, 0).unwrap()
}

fn meta(id: &str, from: &str, subject: &str, labels: &[&str]) -> Meta {
    Meta {
        id: id.into(),
        thread_id: format!("t{id}"),
        from: from.into(),
        to: "Me <me@example.com>".into(),
        subject: subject.into(),
        internal_ms: now().timestamp_millis() - 3_600_000,
        labels: labels.iter().map(|s| s.to_string()).collect(),
        snippet: format!("snippet of {id}"),
        ..Default::default()
    }
}

fn cfg(mode: &str) -> Config {
    let mut c = Config { timezone: "Europe/Paris".into(), ..Default::default() };
    c.calendar.enabled = false;
    c.accounts = vec![AccountConfig { id: "perso".into(), ..Default::default() }];
    let m = &mut c.mail;
    m.ignore = vec!["attendance.example".into()];
    m.ignore_subjects = vec!["émargement".into()];
    m.categories = vec![
        MailCategory { id: "courses".into(), description: "my courses".into(), minimal: false, suggest: true },
        MailCategory {
            id: "jobs".into(),
            description: "internship applications".into(),
            minimal: false,
            suggest: true,
        },
        MailCategory { id: "private".into(), description: "health, family".into(), minimal: true, suggest: true },
    ];
    m.rules =
        vec![MailRule { category: "courses".into(), subject_prefix: vec!["[ab12]".into()], ..Default::default() }];
    m.watch = vec![MailWatch {
        name: "employer".into(),
        from: vec!["corp.example".into()],
        except: vec!["[council]".into()],
        summary_mode: mode.into(),
    }];
    m.projects.insert("school.example".into(), "School".into());
    c
}

type Log = Arc<Mutex<Vec<(String, String)>>>;

/// Mock model: answers from keywords of each <mail> envelope.
fn provider(log: Log) -> Provider {
    Provider::Mock(Arc::new(move |req: &Request| {
        log.lock().unwrap().push((req.purpose.to_string(), req.prompt.clone()));
        if req.purpose == "drafts" {
            let drafts: Vec<serde_json::Value> = req
                .prompt
                .lines()
                .filter_map(|l| l.strip_prefix("<mail m=\""))
                .map(|rest| rest.split('"').next().unwrap().parse::<usize>().unwrap())
                .map(|n| serde_json::json!({"m": n, "reply": format!("Bonjour,\n\nRéponse {n} : [à compléter].")}))
                .collect();
            return Ok(serde_json::json!({ "drafts": drafts }).to_string());
        }
        let mut mails = vec![];
        let mut items = vec![];
        let mut current: Option<(usize, String)> = None;
        for line in req.prompt.lines() {
            if let Some(rest) = line.strip_prefix("<mail m=\"") {
                let n: usize = rest.split('"').next().unwrap().parse().unwrap();
                current = Some((n, line.to_string()));
                continue;
            }
            if line == "</mail>" {
                let (n, head) = current.take().unwrap();
                let mut a = serde_json::json!({
                    "m": n,
                    "sum": format!("Summary {n} with private details"),
                    "cat": "other",
                    "reply": true,
                });
                if head.contains("Interview") {
                    a["cat"] = "jobs".into();
                    a["act"] = "confirm the slot".into();
                    a["due"] = "2026-12-09".into();
                    items.push(serde_json::json!({"t":"deadline","b":n,"title":"Interview","date":"2026-12-10"}));
                    items.push(
                        serde_json::json!({"t":"task","b":n,"title":"Confirm interview slot","due":"2026-12-09"}),
                    );
                    // Not allowed from mail.
                    items.push(serde_json::json!({"t":"profile","b":n,"key":"x","value":"y"}));
                }
                if head.contains("Maybe") {
                    a["imp"] = "doubt".into();
                }
                if head.contains("Old news") {
                    items.push(serde_json::json!({"t":"deadline","b":n,"title":"Past event","date":"2026-11-20"}));
                }
                if head.contains("Checkup") {
                    a["cat"] = "private".into();
                    items.push(
                        serde_json::json!({"t":"deadline","b":n,"title":"Checkup at the clinic","date":"2026-12-11"}),
                    );
                }
                if head.contains("Planning") {
                    a["sum"] = "New planning for next week".into();
                    a["act"] = "send availabilities".into();
                    a["due"] = "2026-12-08".into();
                    a["imp"] = "low".into(); // must be ignored for alerts
                }
                mails.push(a);
            }
        }
        Ok(serde_json::json!({"mails": mails, "items": items}).to_string())
    }))
}

fn mailbox() -> FakeMail {
    let f = FakeMail::default();
    f.push(meta("a1", "Teacher <prof@school.example>", "Re: [AB12] Exam room", &["INBOX"]), "The exam is in room B.");
    f.push(meta("a2", "App <noreply@attendance.example>", "Sign now", &["INBOX"]), "sign");
    f.push(meta("a3", "Bot <bot@other.example>", "Rappel d'émargement", &["INBOX"]), "sign");
    f.push(meta("a4", "Boss <boss@corp.example>", "Planning", &["INBOX"]), "Confidential planning body");
    f.push(meta("a5", "HR <hr@corp.example>", "[COUNCIL] Ski trip", &["INBOX"]), "council body");
    let mut news = meta("a6", "Shop <news@shop.example>", "Sale", &["INBOX", "CATEGORY_PROMOTIONS"]);
    news.bulk = true;
    f.push(news, "buy now");
    f.push(
        meta("a7", "Recruiter <talent@bank.example>", "Interview invitation", &["INBOX"]),
        "Please confirm a slot.\n\nOn Mon, X wrote:\n> old",
    );
    f.push(meta("a8", "Club <info@club.example>", "Maybe interesting", &["INBOX"]), "club news");
    f.push(meta("a9", "Clinic <desk@clinic.example>", "Checkup", &["INBOX"]), "appointment details");
    f.push(meta("a10", "Club <events@club.example>", "Old news", &["INBOX"]), "the event took place");
    f
}

fn brain_with(d: &std::path::Path, mode: &str, log: Log) -> Brain {
    Brain::open_with(d, cfg(mode), provider(log), now()).unwrap()
}

fn one<T: rusqlite::types::FromSql>(brain: &Brain, sql: &str) -> T {
    brain.conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn sync_sorts_without_the_model() {
    let d = tempfile::tempdir().unwrap();
    let log: Log = Arc::default();
    let brain = brain_with(d.path(), "local", log.clone());
    let mb = mailbox();
    let r = mail::sync_account(&brain, "perso", &mb).unwrap();
    assert_eq!((r.fetched, r.ignored, r.alerts, r.bootstrap), (8, 2, 1, true));
    // Ignored mail (sender and subject rules): not stored at all.
    assert_eq!(one::<i64>(&brain, "SELECT count(*) FROM messages WHERE ext_id IN ('a2','a3')"), 0);
    let row = |id: &str| -> (String, Option<String>, String, i64, Option<String>) {
        brain
            .conn
            .query_row("SELECT status, category, importance, alert, snippet FROM messages WHERE ext_id=?1", [id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .unwrap()
    };
    assert_eq!(row("a1").1.as_deref(), Some("courses"));
    // Watched mail: alert, no snippet, never pending in local mode.
    assert_eq!(row("a4"), ("done".into(), Some("employer".into()), "normal".into(), 1, None));
    // Works council: low importance, no alert.
    assert_eq!(row("a5"), ("skipped".into(), Some("newsletter".into()), "low".into(), 0, None));
    assert_eq!(row("a6").1.as_deref(), Some("newsletter"));
    assert!(log.lock().unwrap().is_empty(), "sync never calls the model");
    assert!(mb.body_calls.borrow().is_empty(), "sync never reads bodies");

    // Incremental: nothing new, then one new mail, then an expired checkpoint.
    assert_eq!(mail::sync_account(&brain, "perso", &mb).unwrap().fetched, 0);
    mb.push(meta("b1", "Prof <prof@school.example>", "[AB12] Homework", &["INBOX"]), "x");
    let r = mail::sync_account(&brain, "perso", &mb).unwrap();
    assert_eq!((r.fetched, r.bootstrap), (1, false));
    *mb.expired.borrow_mut() = true;
    let r = mail::sync_account(&brain, "perso", &mb).unwrap();
    assert!(r.resumed);
    assert_eq!(r.fetched, 0);
}

#[test]
fn reply_drafts_are_created_in_the_thread_and_never_kept() {
    let d = tempfile::tempdir().unwrap();
    let log: Log = Arc::default();
    let mut c = cfg("local");
    c.accounts[0].services = vec!["mail".into(), "drafts".into()];
    c.mail.signature = "Alex".into();
    c.mail.drafts_skip_categories = vec!["courses".into()];
    let brain = Brain::open_with(d.path(), c, provider(log.clone()), now()).unwrap();
    let mb = mailbox();
    mb.other_drafts.borrow_mut().push(second_brain::mail::gmail::DraftInfo {
        subject: "Written by hand".into(),
        created_ms: now().timestamp_millis(),
    });
    mail::sync_account(&brain, "perso", &mb).unwrap();
    let r = mail::process_pending(&brain, &|_| Some(&mb as &dyn MailApi)).unwrap();
    assert_eq!(r.llm_calls, 1, "the sorting only marks the mails to answer");
    let queued: Vec<String> = brain
        .conn
        .prepare("SELECT m.ext_id FROM mail_drafts d JOIN messages m ON m.id=d.message_id ORDER BY m.ext_id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(r.drafts, queued.len());
    assert!(queued.contains(&"a7".to_string()), "{queued:?}");
    // Skipped category, doubtful, private, watched, ignored and automatic mail: no draft.
    for no in ["a1", "a2", "a3", "a4", "a8", "a9"] {
        assert!(!queued.contains(&no.to_string()), "{no} got a draft");
    }
    assert!(mb.drafts.borrow().is_empty(), "nothing reaches Gmail before the push");
    assert_eq!(one::<i64>(&brain, "SELECT count(*) FROM mail_drafts WHERE body IS NOT NULL"), 0);

    // The replies: one call for all, bodies read again, wrapped as data.
    let w = mail::drafts::write_pending(&brain, &|_| Some(&mb as &dyn MailApi), &[]).unwrap();
    assert_eq!((w.written, w.llm_calls), (queued.len(), 1));
    let prompt = log.lock().unwrap().iter().rev().find(|(p, _)| p == "drafts").unwrap().1.clone();
    assert!(prompt.contains("Please confirm a slot.") && !prompt.contains("> old"), "quoted text removed");
    assert!(!prompt.contains("Confidential") && !prompt.contains("talent@bank.example"));
    assert_eq!(mail::drafts::write_pending(&brain, &|_| Some(&mb as &dyn MailApi), &[]).unwrap().llm_calls, 0);

    let p = mail::drafts::push_pending(&brain, &|_| Some(&mb as &dyn MailApi)).unwrap();
    assert_eq!((p.created, p.failed), (queued.len(), 0));
    let drafts = mb.drafts.borrow().clone();
    let (orig, body) = drafts.iter().find(|(id, _)| id == "a7").unwrap();
    assert_eq!(orig, "a7");
    assert!(body.starts_with("Bonjour,") && body.ends_with("\n\nAlex"), "{body}");
    assert_eq!(
        one::<i64>(&brain, "SELECT count(*) FROM mail_drafts WHERE body IS NOT NULL"),
        0,
        "the text is erased once the draft exists"
    );
    assert_eq!(one::<i64>(&brain, "SELECT count(*) FROM actions WHERE kind='mail_draft'"), queued.len() as i64);
    assert_eq!(mail::drafts::push_pending(&brain, &|_| Some(&mb as &dyn MailApi)).unwrap().created, 0);

    // The day's drafts: Second Brain's, then the others, by subject only.
    let (day, warnings) = mail::drafts::of_day(&brain, brain.today(), &|_| Some(&mb as &dyn MailApi)).unwrap();
    assert!(warnings.is_empty());
    assert!(day.iter().any(|d| d.by_app && d.subject == "Re: Interview invitation"));
    assert!(day.iter().any(|d| !d.by_app && d.subject == "Written by hand"));
    assert_eq!(day.iter().filter(|d| d.subject == "Re: Interview invitation").count(), 1);

    // Without the drafts service, nothing is written.
    let d2 = tempfile::tempdir().unwrap();
    let plain = Brain::open_with(d2.path(), cfg("local"), provider(Arc::default()), now()).unwrap();
    mail::sync_account(&plain, "perso", &mb).unwrap();
    assert_eq!(mail::process_pending(&plain, &|_| Some(&mb as &dyn MailApi)).unwrap().drafts, 0);
}

#[test]
fn processing_sorts_and_only_suggests() {
    let d = tempfile::tempdir().unwrap();
    let log: Log = Arc::default();
    let brain = brain_with(d.path(), "local", log.clone());
    let mb = mailbox();
    mail::sync_account(&brain, "perso", &mb).unwrap();
    let r = mail::process_pending(&brain, &|_| Some(&mb as &dyn MailApi)).unwrap();
    assert_eq!((r.processed, r.llm_calls, r.pending_left, r.doubts), (5, 1, 0, 1));
    assert_eq!(r.suggestions, 2, "interview: one event and one task; private and past: none");

    // Local mode: the watched mail never reached the model; neither did ignored or bulk mail.
    let calls = log.lock().unwrap().clone();
    assert!(calls.iter().all(|(p, _)| p == "mail"));
    let prompt = calls.iter().map(|(_, p)| p.as_str()).collect::<Vec<_>>().join("\n");
    for secret in ["Confidential planning", "council body", "buy now", "sign"] {
        assert!(!prompt.contains(secret), "{secret} reached the model");
    }
    assert!(prompt.contains("cat=\"courses\""), "rule category given to the model");
    assert!(!prompt.contains("> old"), "quoted reply stripped");
    assert!(prompt.contains("<categories>") && prompt.contains("private: health, family (private)"));

    // Nothing was created in the tasks: suggestions wait for the user.
    assert_eq!(one::<i64>(&brain, "SELECT count(*) FROM tasks"), 0);
    let sugg = mail::suggestions(&brain).unwrap();
    assert_eq!(sugg.len(), 2);
    let task = sugg.iter().find(|s| s.describe().starts_with("task")).unwrap();
    let event = sugg.iter().find(|s| s.describe().starts_with("event")).unwrap();
    mail::accept(&brain, task.id).unwrap();
    mail::reject(&brain, event.id).unwrap();
    assert_eq!(one::<String>(&brain, "SELECT status FROM tasks WHERE title='Confirm interview slot'"), "open");
    assert_eq!(one::<i64>(&brain, "SELECT count(*) FROM tasks"), 1);
    assert!(mail::accept(&brain, event.id).is_err(), "a rejected suggestion cannot be accepted");

    // A suggestion whose date passes leaves the queue.
    brain
        .conn
        .execute(
            "INSERT INTO mail_suggestions(message_id, item, created_at) SELECT id, ?1, 'x' FROM messages WHERE ext_id='a7'",
            [r#"{"t":"deadline","b":1,"title":"Gone","date":"2026-12-01"}"#],
        )
        .unwrap();
    assert_eq!(mail::expire_suggestions(&brain).unwrap(), 1);

    // Category, action and due date stored; private category: short generic summary only.
    let (cat, act, due): (String, String, String) = brain
        .conn
        .query_row("SELECT category, action, action_due FROM messages WHERE ext_id='a7'", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    assert_eq!((cat.as_str(), act.as_str(), due.as_str()), ("jobs", "confirm the slot", "2026-12-09"));
    let (sum, act): (String, Option<String>) = brain
        .conn
        .query_row("SELECT summary, action FROM messages WHERE ext_id='a9'", [], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    assert!(sum.chars().count() <= 60 && act.is_none());
    assert_eq!(one::<Option<String>>(&brain, "SELECT snippet FROM messages WHERE ext_id='a7'"), None);

    // Second pass: nothing left, no call.
    assert_eq!(mail::process_pending(&brain, &|_| Some(&mb as &dyn MailApi)).unwrap().llm_calls, 0);
}

#[test]
fn watched_mail_in_model_mode_is_summarized_apart_and_never_cached() {
    let d = tempfile::tempdir().unwrap();
    let log: Log = Arc::default();
    let brain = brain_with(d.path(), "model", log.clone());
    let mb = mailbox();
    mail::sync_account(&brain, "perso", &mb).unwrap();
    let r = mail::process_pending(&brain, &|_| Some(&mb as &dyn MailApi)).unwrap();
    assert_eq!(r.llm_calls, 2);
    let calls = log.lock().unwrap().clone();
    let (watch_calls, other): (Vec<_>, Vec<_>) = calls.iter().partition(|(p, _)| p == mail::WATCH_PURPOSE);
    assert_eq!(watch_calls.len(), 1);
    assert!(watch_calls[0].1.contains("Confidential planning") && !watch_calls[0].1.contains("Exam room"));
    assert!(other.iter().all(|(_, p)| !p.contains("Confidential planning")));
    assert_eq!(one::<i64>(&brain, "SELECT count(*) FROM llm_calls WHERE purpose='mail-watch'"), 1);
    assert_eq!(one::<i64>(&brain, "SELECT count(*) FROM llm_cache"), 1, "only the ordinary batch is cached");
    // Alert keeps normal importance even if the model said low; summary and action shown.
    assert_eq!(one::<String>(&brain, "SELECT importance FROM messages WHERE ext_id='a4'"), "normal");
    let lines = mail::alert_lines(&brain, now() - chrono::Duration::days(2)).unwrap();
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains("[employer]") && lines[0].contains("Planning"));
    assert!(
        lines[0].contains("New planning for next week") && lines[0].contains("send availabilities (by 2026-12-08)")
    );
    let section = second_brain::mail::briefing_section(&brain).unwrap();
    assert!(section.contains("## Mail alerts") && section.contains("## Mail to confirm"));
}

#[test]
fn switching_back_to_local_stops_queued_watched_mail() {
    let d = tempfile::tempdir().unwrap();
    let log: Log = Arc::default();
    let mb = mailbox();
    {
        let brain = brain_with(d.path(), "model", log.clone());
        mail::sync_account(&brain, "perso", &mb).unwrap();
        assert_eq!(one::<String>(&brain, "SELECT status FROM messages WHERE ext_id='a4'"), "pending");
    }
    let brain = brain_with(d.path(), "local", log.clone());
    mail::process_pending(&brain, &|_| Some(&mb as &dyn MailApi)).unwrap();
    assert!(log.lock().unwrap().iter().all(|(p, prompt)| p == "mail" && !prompt.contains("Confidential")));
    assert_eq!(one::<String>(&brain, "SELECT status FROM messages WHERE ext_id='a4'"), "done");
    assert_eq!(mb.body_calls.borrow().get("a4"), None, "body never downloaded");
}

#[test]
fn answers_become_lasting_rules() {
    let d = tempfile::tempdir().unwrap();
    let log: Log = Arc::default();
    let brain = brain_with(d.path(), "local", log.clone());
    let mb = mailbox();
    mail::sync_account(&brain, "perso", &mb).unwrap();
    mail::process_pending(&brain, &|_| Some(&mb as &dyn MailApi)).unwrap();
    let doubt: i64 = one(&brain, "SELECT id FROM messages WHERE importance='doubt'");

    // "Unimportant, and the whole sender": stored mail updated, future mail sorted without the model.
    assert_eq!(mail::answer(&brain, doubt, Some("low"), None, Scope::Sender).unwrap(), 1);
    assert_eq!(one::<i64>(&brain, "SELECT count(*) FROM messages WHERE importance='doubt'"), 0);
    mb.push(meta("c1", "Club <INFO@club.example>", "Weekly news", &["INBOX"]), "news");
    mail::sync_account(&brain, "perso", &mb).unwrap();
    assert_eq!(one::<String>(&brain, "SELECT status FROM messages WHERE ext_id='c1'"), "skipped");

    // "Keep" on a newsletter by subject pattern: read by the model at the next pass.
    let promo: i64 = one(&brain, "SELECT id FROM messages WHERE ext_id='a6'");
    mail::answer(&brain, promo, Some("normal"), None, Scope::Subject("Sale".into())).unwrap();
    assert_eq!(one::<String>(&brain, "SELECT status FROM messages WHERE ext_id='a6'"), "pending");

    // Move to a category; unknown category and too short pattern refused.
    let rec: i64 = one(&brain, "SELECT id FROM messages WHERE ext_id='a7'");
    mail::answer(&brain, rec, None, Some("courses"), Scope::Mail).unwrap();
    assert_eq!(one::<String>(&brain, "SELECT category FROM messages WHERE ext_id='a7'"), "courses");
    assert!(mail::answer(&brain, rec, None, Some("nope"), Scope::Mail).is_err());
    assert!(mail::answer(&brain, rec, Some("low"), None, Scope::Subject("a".into())).is_err(), "too short");

    // Alerts are never downgraded by an answer.
    let alert: i64 = one(&brain, "SELECT id FROM messages WHERE ext_id='a4'");
    mail::answer(&brain, alert, Some("low"), None, Scope::Mail).unwrap();
    assert_eq!(one::<String>(&brain, "SELECT importance FROM messages WHERE ext_id='a4'"), "normal");
}

#[test]
fn reclassify_applies_new_rules_to_stored_mail() {
    let d = tempfile::tempdir().unwrap();
    let log: Log = Arc::default();
    let mb = mailbox();
    {
        let mut c = cfg("local");
        c.mail.ignore.clear();
        c.mail.ignore_subjects.clear();
        c.mail.watch.clear();
        let brain = Brain::open_with(d.path(), c, provider(log.clone()), now()).unwrap();
        mail::sync_account(&brain, "perso", &mb).unwrap();
        assert_eq!(one::<i64>(&brain, "SELECT count(*) FROM messages"), 10);
    }
    // Rules added afterwards: offline re-sort (no network).
    let brain = brain_with(d.path(), "local", log.clone());
    let r = mail::reclassify(&brain, None).unwrap();
    assert_eq!(r.removed, 2, "ignored mail deleted from the base");
    assert_eq!(one::<i64>(&brain, "SELECT alert FROM messages WHERE ext_id='a4'"), 1);
    assert_eq!(one::<Option<String>>(&brain, "SELECT snippet FROM messages WHERE ext_id='a4'"), None);
    // With the mailbox: headers re-read (no body).
    let lookup = |_: &str| Some(&mb as &dyn MailApi);
    let r = mail::reclassify(&brain, Some(&lookup)).unwrap();
    assert!(r.refetched > 0 && r.failed == 0);
    assert!(mb.body_calls.borrow().is_empty());
    assert!(log.lock().unwrap().is_empty(), "re-sorting never calls the model");
}

#[test]
fn no_model_leaves_mail_pending() {
    let d = tempfile::tempdir().unwrap();
    let brain = Brain::open_with(d.path(), cfg("local"), Provider::None, now()).unwrap();
    let mb = mailbox();
    mail::sync_account(&brain, "perso", &mb).unwrap();
    let r = mail::process_pending(&brain, &|_| Some(&mb as &dyn MailApi)).unwrap();
    assert_eq!((r.processed, r.llm_calls), (0, 0));
    assert!(r.pending_left > 0);
    assert!(mb.body_calls.borrow().is_empty());
}

#[test]
fn zero_calls_per_pass_pauses_the_model() {
    let d = tempfile::tempdir().unwrap();
    let log: Log = Arc::default();
    let mut c = cfg("local");
    c.mail.max_calls_per_pass = 0;
    let brain = Brain::open_with(d.path(), c, provider(log.clone()), now()).unwrap();
    let mb = mailbox();
    mail::sync_account(&brain, "perso", &mb).unwrap();
    let r = mail::process_pending(&brain, &|_| Some(&mb as &dyn MailApi)).unwrap();
    assert_eq!(r.llm_calls, 0);
    assert!(log.lock().unwrap().is_empty());
}

#[test]
fn a_mail_deleted_before_being_read_is_skipped() {
    let d = tempfile::tempdir().unwrap();
    let log: Log = Arc::default();
    let brain = brain_with(d.path(), "local", log);
    let mb = mailbox();
    mail::sync_account(&brain, "perso", &mb).unwrap();
    mb.push(meta("z1", "Prof <prof@school.example>", "[AB12] Gone", &["INBOX"]), "x");
    mb.push(meta("z2", "Prof <prof@school.example>", "[AB12] Kept", &["INBOX"]), "x");
    mb.gone.borrow_mut().insert("z1".into());
    let r = mail::sync_account(&brain, "perso", &mb).unwrap();
    assert_eq!(r.fetched, 1);
    assert_eq!(one::<i64>(&brain, "SELECT count(*) FROM messages WHERE ext_id='z1'"), 0);
    assert_eq!(one::<i64>(&brain, "SELECT count(*) FROM messages WHERE ext_id='z2'"), 1);
}

/// Slack read through the same pipeline: stored with source `slack`, sorted by the
/// same sender rules, never read twice.
#[test]
fn slack_messages_are_sorted_like_mail() {
    use second_brain::mail::slack::{Filter, Slack, SlackHttp};
    struct FakeSlack;
    impl SlackHttp for FakeSlack {
        fn call(&self, method: &str, params: &[(&str, &str)]) -> anyhow::Result<serde_json::Value> {
            let p: std::collections::HashMap<&str, &str> = params.iter().copied().collect();
            let t = |h: i64| format!("{}.000100", now().timestamp() - h * 3600);
            Ok(match method {
                "auth.test" => serde_json::json!({"ok": true, "user_id": "UME"}),
                "users.info" => serde_json::json!({"ok": true, "user": {"profile": {
                    "display_name": "Lead", "email": "lead@school.example"}}}),
                "users.conversations" => serde_json::json!({"ok": true, "channels": [
                    {"id": "C1", "name": "team"}, {"id": "C2", "name": "random"}]}),
                "conversations.history" if p["channel"] == "C1" => {
                    let oldest: f64 = p["oldest"].parse().unwrap();
                    let all = [
                        serde_json::json!({"ts": t(5), "user": "UL", "text": "[AB12] meeting moved to Monday 6pm"}),
                        serde_json::json!({"ts": t(4), "user": "UL", "text": "ok"}),
                    ];
                    let keep: Vec<_> = all
                        .into_iter()
                        .filter(|m| m["ts"].as_str().unwrap().parse::<f64>().unwrap() >= oldest)
                        .collect();
                    serde_json::json!({"ok": true, "messages": keep})
                }
                "conversations.history" => serde_json::json!({"ok": true, "messages": [
                    {"ts": t(3), "user": "UL", "text": "lunch anyone today at noon?"}]}),
                _ => anyhow::bail!("unexpected {method}"),
            })
        }
    }
    let d = tempfile::tempdir().unwrap();
    let log: Log = Arc::default();
    let mut c = cfg("local");
    c.accounts.push(AccountConfig {
        id: "team".into(),
        kind: "slack".into(),
        ignore_channels: vec!["random".into()],
        ..Default::default()
    });
    c.validate().unwrap();
    let brain = Brain::open_with(d.path(), c, provider(log.clone()), now()).unwrap();
    let filter = Filter { channels: vec![], ignore_channels: vec!["random".into()] };
    let api = Slack::new(FakeSlack, filter, Box::new(|| now().timestamp() as f64));
    assert_eq!(api.source(), "slack");
    let r = mail::sync_account(&brain, "team", &api).unwrap();
    assert_eq!((r.fetched, r.bootstrap), (1, true));
    let (source, sender, recipients, category): (String, String, String, Option<String>) = brain
        .conn
        .query_row("SELECT source, sender, recipients, category FROM messages WHERE account='team'", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .unwrap();
    assert_eq!(source, "slack");
    assert_eq!(sender, "Lead <lead@school.example>");
    assert_eq!(recipients, "#team");
    assert_eq!(category.as_deref(), Some("courses"), "[AB12] in the first line: same subject rule as mail");
    assert_eq!(mail::sync_account(&brain, "team", &api).unwrap().fetched, 0, "never stored twice");
    assert!(log.lock().unwrap().is_empty(), "sync never calls the model");
}

#[test]
fn slack_accounts_only_read_messages() {
    let bad = AccountConfig {
        id: "team".into(),
        kind: "slack".into(),
        services: vec!["calendar".into()],
        ..Default::default()
    };
    assert!(bad.validate().is_err());
    let not_slack = AccountConfig { id: "g".into(), channels: vec!["x".into()], ..Default::default() };
    assert!(not_slack.validate().is_err());
}
