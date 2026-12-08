//! `sb hello` and `sb bye` with fictitious data, a mock model and a fake mailbox
//! (no network, no paid call).

use chrono::{DateTime, TimeZone, Utc};
use second_brain::Brain;
use second_brain::config::{AccountConfig, Config, MailWatch};
use second_brain::daily;
use second_brain::inference::{Provider, Request};
use second_brain::mail::gmail::{FakeMail, MailApi, Meta};
use std::sync::{Arc, Mutex};

type Log = Arc<Mutex<Vec<(String, String)>>>;

/// Tuesday 8 December 2026, 07:30 in Paris.
fn morning() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 8, 6, 30, 0).unwrap()
}

fn cfg() -> Config {
    let mut c = Config { timezone: "Europe/Paris".into(), language: "fr".into(), ..Default::default() };
    c.calendar.enabled = false;
    c.accounts = vec![AccountConfig { id: "perso".into(), ..Default::default() }];
    c.mail.watch = vec![MailWatch {
        name: "employer".into(),
        from: vec!["corp.example".into()],
        summary_mode: "local".into(),
        ..Default::default()
    }];
    c
}

fn provider(log: Log) -> Provider {
    Provider::Mock(Arc::new(move |req: &Request| {
        log.lock().unwrap().push((req.purpose.to_string(), req.prompt.clone()));
        Ok("Commence par relire la thermodynamique avant le partiel.".into())
    }))
}

fn brain(d: &std::path::Path, c: Config, log: Log, now: DateTime<Utc>) -> Brain {
    Brain::open_with(d, c, provider(log), now).unwrap()
}

fn day_data(b: &Brain) {
    b.conn
        .execute_batch(
            "INSERT INTO cal_events(account, calendar, cal_id, event_id, title, location, start, end, all_day, kind, seen_at) VALUES
              ('perso','Cours','c','e1','Cours de maths','Amphi A','2026-12-08T07:00:00Z','2026-12-08T08:45:00Z',0,'course','x'),
              ('perso','Éval','c','e2','Partiel de thermodynamique','Salle B12','2026-12-08T09:00:00Z','2026-12-08T11:00:00Z',0,'exam','x'),
              ('perso','Asso','c','e3','Réunion projet','https://meet.example/abc','2026-12-08T10:30:00Z','2026-12-08T11:30:00Z',0,'other','x'),
              ('perso','Cours','c','e4','Soutenance de projet','Salle C3','2026-12-09T13:00:00Z','2026-12-09T14:00:00Z',0,'other','x'),
              ('perso','Cours','c','e5','Réunion du club','Local','2026-12-09T17:00:00Z','2026-12-09T18:00:00Z',0,'other','x');
             INSERT INTO tasks(title, norm, status, kind, due, origin, created_at, updated_at) VALUES
              ('Rendre le rapport de TP','rendre le rapport de tp','open','task','2026-12-08','user','x','x'),
              ('Réviser la thermodynamique','reviser la thermodynamique','open','task','2026-12-07','user','x','x'),
              ('Acheter du pain','acheter du pain','open','task','2026-12-08','user','x','x');
             INSERT INTO messages(account, source, ext_id, direction, sender, subject, received_at, status, summary,
                sensitive, fetched_at, category, importance, watch, alert)
             VALUES ('perso','gmail','w1','in','Boss <boss@corp.example>','Confidential planning','2026-12-08T06:00:00Z',
                'done',NULL,0,'x','employer','normal','employer',1);",
        )
        .unwrap();
}

fn mailbox() -> FakeMail {
    let f = FakeMail::default();
    f.push(
        Meta {
            id: "n1".into(),
            thread_id: "t1".into(),
            from: "Prof <prof@school.example>".into(),
            to: "Me <me@example.com>".into(),
            subject: "Salle changée".into(),
            internal_ms: morning().timestamp_millis() - 600_000,
            labels: vec!["INBOX".into()],
            snippet: "La salle change".into(),
            ..Default::default()
        },
        "La salle change.",
    );
    f
}

#[test]
fn hello_shows_the_important_items_first_with_one_call_at_most() {
    let d = tempfile::tempdir().unwrap();
    let log: Log = Arc::default();
    let mut b = brain(d.path(), cfg(), log.clone(), morning());
    day_data(&b);
    // A journal line read by the rules; a free paragraph that needs the model waits.
    std::fs::write(
        b.vault().join("journal/2026-12-08.md"),
        "- [ ] Appeler la banque demain\n\nJ'ai eu une longue discussion sur le projet de fin d'études et ses suites.\n",
    )
    .unwrap();
    let mb = mailbox();
    let mf = |_: &str| Some(&mb as &dyn MailApi);

    let r = daily::hello(&mut b, Some(&mf), None, true).unwrap();
    let md = &r.markdown;
    println!("{md}");
    assert_eq!(r.llm_calls, 1);
    let calls = log.lock().unwrap().clone();
    assert_eq!(calls.len(), 1, "the journal and the mail wait for the evening pass");
    assert_eq!(calls[0].0, "hello");
    assert!(!calls[0].1.contains("Confidential"), "mail never reaches the model here");

    assert!(md.starts_with("# Bonjour - mardi 8 décembre"));
    let imp = md.find("## Important").unwrap();
    assert!(imp < md.find("## Agenda du jour").unwrap(), "important items come first");
    let partiel = md.lines().find(|l| l.contains("Partiel de thermodynamique")).unwrap();
    assert!(partiel.starts_with("- 10:00-12:00 **Partiel de thermodynamique** (évaluation) · Salle B12"));
    assert!(partiel.contains("dans 2 h 30"), "{partiel}");
    assert!(partiel.contains("chevauche « Réunion projet » (11:30-12:30)"), "{partiel}");
    assert!(partiel.contains("trajet : 15 min après « Cours de maths »"), "{partiel}");
    assert!(partiel.contains("préparation : #2 Réviser la thermodynamique"), "{partiel}");
    let meeting = md.lines().find(|l| l.contains("**Réunion projet**")).unwrap();
    assert!(meeting.contains("en ligne"), "{meeting}");
    assert!(md.contains("**Rendre le rapport de TP** (rendu) — échéance aujourd'hui"));
    assert!(md.contains("**Soutenance de projet** (présentation) · Salle C3 — demain"));
    assert!(!md.contains("Réunion du club"), "tomorrow's meetings wait for tomorrow");
    assert!(!md.lines().any(|l| l.contains("**Acheter du pain**")), "an ordinary task is not important");
    assert!(!md.lines().any(|l| l.contains("**Cours de maths**")), "an ordinary course is not important");
    let agenda = &md[md.find("## Agenda du jour").unwrap()..];
    assert!(agenda.contains("- 08:00-09:45 Cours de maths · Amphi A\n- 10:00-12:00 Partiel de thermodynamique"));
    assert!(md.contains("- #2 Réviser la thermodynamique · échéance lundi 7 décembre (hier, en retard)"));
    assert!(md.contains("- #4 Appeler la banque · échéance mercredi 9 décembre (demain)"));
    assert!(md.contains("> Commence par relire la thermodynamique"));
    assert!(md.contains("## Alertes mails"));

    // The journal's explicit syntax was read; the free paragraph waits for the model.
    let task: i64 =
        b.conn.query_row("SELECT count(*) FROM tasks WHERE title LIKE 'Appeler la banque%'", [], |r| r.get(0)).unwrap();
    assert_eq!(task, 1);
    let pending: i64 =
        b.conn.query_row("SELECT count(*) FROM blocks WHERE status='pending'", [], |r| r.get(0)).unwrap();
    assert!(pending >= 1);
    // New mail fetched, read only: stored, not sorted, nothing written in the mailbox.
    let status: String = b.conn.query_row("SELECT status FROM messages WHERE ext_id='n1'", [], |r| r.get(0)).unwrap();
    assert_eq!(status, "pending");
    assert!(mb.drafts.borrow().is_empty());
    assert!(!b.llm_deferred, "the model is allowed again after the morning pass");
}

#[test]
fn hello_without_model_or_budget_makes_no_call() {
    let d = tempfile::tempdir().unwrap();
    let log: Log = Arc::default();
    let mut b = brain(d.path(), cfg(), log.clone(), morning());
    day_data(&b);
    let r = daily::hello(&mut b, None, None, false).unwrap();
    assert_eq!(r.llm_calls, 0);
    assert!(r.markdown.contains("Partiel de thermodynamique"));

    let d2 = tempfile::tempdir().unwrap();
    let mut c = cfg();
    c.budget.max_calls_per_day = 0;
    let mut b2 = brain(d2.path(), c, log.clone(), morning());
    day_data(&b2);
    let r2 = daily::hello(&mut b2, None, None, true).unwrap();
    assert_eq!(r2.llm_calls, 0);
    assert!(!r2.markdown.contains("\n> "), "no model note when the budget is spent");
    assert!(log.lock().unwrap().is_empty());
}

#[test]
fn an_empty_day_says_so() {
    let d = tempfile::tempdir().unwrap();
    let log: Log = Arc::default();
    let mut b = brain(d.path(), cfg(), log.clone(), morning());
    let r = daily::hello(&mut b, None, None, true).unwrap();
    assert!(r.markdown.contains("Ni réunion, ni évaluation, ni rendu aujourd'hui."));
    assert_eq!(r.llm_calls, 0, "nothing important: no call");
}
