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
    // Notes are plain text read by the model: the morning reads none, both wait for the evening.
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
    assert!(!md.contains("Appeler la banque"), "no task from the journal before the evening pass");
    assert!(md.contains("> Commence par relire la thermodynamique"));
    // Mail: what matters and counts, never the list.
    assert!(md.contains("## Mails\n- Alerte [employer]"));
    assert!(!md.contains("Salle changée"), "an ordinary mail is counted, not listed");
    assert!(md.contains("- Reçus en 24 h : 2 (à trier 1 · employer 1)"), "{md}");

    // The journal is scanned without the model: its blocks (checkbox included) wait for it.
    let task: i64 =
        b.conn.query_row("SELECT count(*) FROM tasks WHERE title LIKE 'Appeler la banque%'", [], |r| r.get(0)).unwrap();
    assert_eq!(task, 0);
    let pending: i64 =
        b.conn.query_row("SELECT count(*) FROM blocks WHERE status='pending'", [], |r| r.get(0)).unwrap();
    assert!(pending >= 2, "{pending}");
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

// ---------------------------------------------------------------------------
// sb bye

/// Tuesday 8 December 2026, 20:00 in Paris.
fn evening() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 8, 19, 0, 0).unwrap()
}

fn evening_data(b: &Brain) {
    b.conn
        .execute_batch(
            r#"INSERT INTO messages(account, source, ext_id, direction, sender, subject, received_at, status, summary,
                sensitive, fetched_at, category, importance)
             VALUES ('perso','gmail','m1','in','School <office@school.example>','Créneau d''entretien','2026-12-08T09:00:00Z',
                'done','Choisir un créneau',0,'x','school','normal');
             INSERT INTO mail_suggestions(message_id, item, created_at)
               SELECT id, '{"t":"task","b":1,"title":"Confirmer le créneau","due":"2026-12-10"}', 'x' FROM messages WHERE ext_id='m1';
             INSERT INTO mail_suggestions(message_id, item, created_at)
               SELECT id, '{"t":"task","b":1,"title":"Envoyer le CV","due":"2026-12-11"}', 'x' FROM messages WHERE ext_id='m1';
             INSERT INTO mail_drafts(message_id, account, body, status, ext_draft_id, created_at, pushed_at)
               SELECT id, 'perso', NULL, 'created', 'd1', '2026-12-08T19:00:00Z', '2026-12-08T19:00:00Z' FROM messages WHERE ext_id='m1';
             INSERT INTO tasks(title, norm, status, kind, due, estimate_min, origin, created_at, updated_at) VALUES
              ('Préparer le dossier','preparer le dossier','open','task','2026-12-11',60,'user','x','x'),
              ('Appeler la scolarité','appeler la scolarite','proposed','task',NULL,NULL,'user','x','x');
             INSERT INTO cal_proposals(origin, op, title, start, end, created_at)
             VALUES ('user','create','Atelier CV','2026-12-10T15:00:00Z','2026-12-10T16:00:00Z','x');"#,
        )
        .unwrap();
}

fn count(b: &Brain, sql: &str) -> i64 {
    b.conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn bye_asks_before_every_write_and_never_sends() {
    use daily::Reply::*;
    let d = tempfile::tempdir().unwrap();
    let log: Log = Arc::default();
    let b = brain(d.path(), cfg(), log.clone(), evening());
    evening_data(&b);
    let mb = FakeMail::default();
    mb.other_drafts.borrow_mut().push(second_brain::mail::gmail::DraftInfo {
        subject: "Question sur le stage".into(),
        created_ms: evening().timestamp_millis() - 3_600_000,
    });
    let mf = |_: &str| Some(&mb as &dyn MailApi);

    // Plan: yes. Event proposal: no. First suggestion: yes. Then quit.
    let mut ask = daily::Scripted::new(&[Yes, No, Yes, Quit]);
    let r = daily::bye(&b, Some(&mf), None, &mut ask, true).unwrap();
    let out = &ask.out;
    println!("{out}\n{:#?}", ask.questions);

    assert!(out.starts_with("# Bonsoir - mardi 8 décembre"));
    assert_eq!(ask.questions.len(), 4, "nothing asked after quitting");
    assert!(ask.questions[0].starts_with("Appliquer ce plan"));
    assert!(out.contains("Plan proposé (rien n'est encore écrit)") && out.contains("Préparer le dossier"));
    assert!(r.plan_applied);
    assert!(count(&b, "SELECT count(*) FROM sessions WHERE status='planned'") >= 1);

    assert!(ask.questions[1].contains("Atelier CV"));
    assert_eq!(count(&b, "SELECT count(*) FROM cal_proposals WHERE status='rejected'"), 1);

    assert!(ask.questions[2].contains("Confirmer le créneau") && ask.questions[2].contains("Créneau d'entretien"));
    assert_eq!(count(&b, "SELECT count(*) FROM tasks WHERE title='Confirmer le créneau' AND status='open'"), 1);
    assert_eq!(count(&b, "SELECT count(*) FROM mail_suggestions WHERE status='pending'"), 1, "left after quitting");
    assert_eq!(count(&b, "SELECT count(*) FROM tasks WHERE title='Appeler la scolarité' AND status='proposed'"), 1);
    assert_eq!((r.accepted, r.rejected, r.left), (1, 1, 2), "the plan is counted apart");

    // Drafts: listed with their subject, never sent nor created here.
    assert!(out.contains("- [perso] Re: Créneau d'entretien\n"));
    assert!(out.contains("- [perso] Question sur le stage (pas de Second Brain)"));
    assert!(out.contains("Rien n'est envoyé"));
    assert_eq!(r.drafts, 2);
    assert!(mb.drafts.borrow().is_empty());

    // The evening pass is done for today; the only call is the synthesis, without mail.
    assert_eq!(second_brain::db::kv_get(&b.conn, "last_pad_date").unwrap().as_deref(), Some("2026-12-08"));
    let calls = log.lock().unwrap().clone();
    assert_eq!(calls.len(), 1);
    assert_eq!(r.llm_calls, 1);
    assert_eq!(calls[0].0, "bye");
    assert!(calls[0].1.contains("<recap>") && calls[0].1.contains("## Demain"));
    for never in ["Créneau", "Mails du jour", "Alertes", "Question sur le stage"] {
        assert!(!calls[0].1.contains(never), "{never} reached the model");
    }
    assert!(out.contains("\n> Commence par relire"));
    let recap = std::fs::read_to_string(r.recap.as_ref().unwrap()).unwrap();
    assert!(recap.contains("## Synthèse\nCommence par relire"));
    assert!(r.recap.as_ref().is_some_and(|p| p.ends_with("summaries/evening/2026-12-08.md") && p.exists()));
}

#[test]
fn bye_without_answers_writes_nothing_but_the_recap() {
    let d = tempfile::tempdir().unwrap();
    let log: Log = Arc::default();
    let b = brain(d.path(), cfg(), log.clone(), evening());
    evening_data(&b);
    let mut ask = daily::Scripted::new(&[]);
    let r = daily::bye(&b, None, None, &mut ask, false).unwrap();
    assert!(!r.plan_applied);
    assert_eq!((r.accepted, r.rejected), (0, 0));
    assert_eq!(r.left, 4, "proposal, two suggestions, proposed task");
    assert_eq!(count(&b, "SELECT count(*) FROM sessions"), 0);
    assert_eq!(count(&b, "SELECT count(*) FROM cal_proposals WHERE status='pending'"), 1);
    assert_eq!(count(&b, "SELECT count(*) FROM mail_suggestions WHERE status='pending'"), 2);
    assert_eq!(r.drafts, 1, "the app's own drafts are known without the mailbox");
    assert!(r.recap.is_some());
}

#[test]
fn meetings_are_found_by_word_or_teams_link_and_mail_shows_due_dates_and_requests() {
    let d = tempfile::tempdir().unwrap();
    let log: Log = Arc::default();
    let mut b = brain(d.path(), cfg(), log.clone(), morning());
    b.conn
        .execute_batch(
            "INSERT INTO cal_events(account, calendar, cal_id, event_id, title, location, start, end, all_day, kind, seen_at) VALUES
              ('pro','primary','c','t1','Synchro hebdo','https://teams.microsoft.com/l/meetup-join/abc','2026-12-08T09:00:00Z','2026-12-08T09:30:00Z',0,'other','x'),
              ('pro','primary','c','t2','Point d''avancement','Bâtiment 2','2026-12-08T13:00:00Z','2026-12-08T13:30:00Z',0,'other','x'),
              ('pro','primary','c','t3','Déjeuner','Cafétéria','2026-12-08T11:00:00Z','2026-12-08T12:00:00Z',0,'other','x');
             INSERT INTO messages(account, source, ext_id, direction, sender, subject, received_at, status, summary,
                sensitive, fetched_at, category, importance, action, action_due) VALUES
              ('perso','gmail','a1','in','Office <office@school.example>','Dossier à rendre','2026-12-06T10:00:00Z','done',
                'Dossier demandé',0,'x','school','normal','envoyer le dossier','2026-12-10'),
              ('perso','gmail','a2','in','Club <club@example.org>','Question','2026-12-08T05:00:00Z','done',
                'Une question',0,'x','asso','normal','répondre sur la date',NULL),
              ('perso','gmail','a3','in','Shop <news@shop.example>','Promo','2026-12-08T04:00:00Z','done',
                'Promo',0,'x','newsletter','low',NULL,NULL);",
        )
        .unwrap();
    let md = daily::hello(&mut b, None, None, false).unwrap().markdown;
    println!("{md}");
    let teams = md.lines().find(|l| l.contains("**Synchro hebdo**")).unwrap();
    assert!(teams.contains("(rendez-vous) · Teams —") && !md.contains("teams.microsoft"), "{teams}");
    let point = md.lines().find(|l| l.contains("**Point d'avancement**")).unwrap();
    assert!(point.contains("présentiel"), "{point}");
    assert!(!md.contains("**Déjeuner**"));
    assert!(md.contains("- Échéance 10/12 : envoyer le dossier [school]"));
    assert!(md.contains("- Demande : répondre sur la date [asso]"));
    assert!(md.contains("- Reçus en 24 h : 2 (asso 1 · newsletter 1)"), "{md}");
    assert!(!md.contains("Promo") && !md.contains("Dossier à rendre"), "subjects never listed");
}

#[test]
fn auto_mode_is_offered_after_seven_days_of_right_proposals_only() {
    use second_brain::actions::proposal_streak;
    let d = tempfile::tempdir().unwrap();
    let log: Log = Arc::default();
    let b = brain(d.path(), cfg(), log.clone(), evening());
    let add = |day: u32, status: &str| {
        b.conn
            .execute(
                "INSERT INTO cal_proposals(origin, op, title, status, created_at, decided_at)
                 VALUES ('mail','create','Événement', ?1, 'x', ?2)",
                rusqlite::params![status, format!("2026-12-{day:02}T12:00:00Z")],
            )
            .unwrap();
    };
    add(1, "rejected");
    for day in 2..=7 {
        add(day, "applied");
    }
    assert_eq!(proposal_streak(&b).unwrap(), 6);
    let r = daily::bye(&b, None, None, &mut daily::Scripted::new(&[]), false).unwrap();
    assert!(!r.auto_offered, "6 days are not enough");

    add(8, "applied");
    add(8, "applied");
    assert_eq!(proposal_streak(&b).unwrap(), 7);
    let mut ask = daily::Scripted::new(&[]);
    let r = daily::bye(&b, None, None, &mut ask, false).unwrap();
    assert!(r.auto_offered);
    assert!(ask.out.contains("`calendar_writes = \"auto\"`") && ask.out.contains("Rien n'est changé sans toi"));
    assert_eq!(b.cfg.autonomy.calendar_writes, "dry-run");
    let again = daily::bye(&b, None, None, &mut daily::Scripted::new(&[]), false).unwrap();
    assert!(!again.auto_offered, "offered once a week at most");

    // An undone proposal is a correction: the run starts again.
    b.conn
        .execute_batch(
            "INSERT INTO actions(ts, actor, kind, summary, undone_at) VALUES ('x','user','agenda_write','x','x');
             UPDATE cal_proposals SET action_id = last_insert_rowid() WHERE decided_at LIKE '2026-12-08%';",
        )
        .unwrap();
    assert_eq!(proposal_streak(&b).unwrap(), 0);
}

#[test]
fn bye_writes_what_to_say_in_one_drafts_call_and_lists_it() {
    let d = tempfile::tempdir().unwrap();
    let log: Log = Arc::default();
    let l = log.clone();
    let p = Provider::Mock(Arc::new(move |req: &Request| {
        l.lock().unwrap().push((req.purpose.to_string(), req.prompt.clone()));
        Ok(if req.purpose == "drafts" {
            r#"{"drafts":[{"n":1,"channel":"slack","to":"[à compléter]","text":"Salut, [à compléter]"}]}"#.into()
        } else {
            "Bonne soirée.".into()
        })
    }));
    let b = Brain::open_with(d.path(), cfg(), p, evening()).unwrap();
    b.conn
        .execute_batch(
            "INSERT INTO tasks(title, norm, status, kind, origin, created_at, updated_at)
             VALUES ('Écrire sur Slack au groupe de TP','ecrire sur slack au groupe de tp','open','task','user','x','x');",
        )
        .unwrap();
    let mut ask = daily::Scripted::new(&[]);
    let r = daily::bye(&b, None, None, &mut ask, true).unwrap();
    let out = &ask.out;
    println!("{out}");
    let purposes: Vec<String> = log.lock().unwrap().iter().map(|(p, _)| p.clone()).collect();
    assert_eq!(purposes.iter().filter(|p| *p == "drafts").count(), 1, "{purposes:?}");
    assert!(out.contains("### Slack · [à compléter] — à copier\n\nSalut, [à compléter]"));
    assert!(out.contains("- Slack · [à compléter] : Salut, [à compléter] (à copier)"));
    assert_eq!(r.drafts, 1);
    assert_eq!(r.llm_calls, 2, "drafts, then the synthesis");
}
