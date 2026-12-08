//! The web's "Aujourd'hui", "Ce soir" and "Objectifs" reads (fictitious data, no model,
//! no network).

use chrono::{TimeZone, Utc};
use second_brain::Brain;
use second_brain::api_web;
use second_brain::config::{Config, MailWatch};
use second_brain::inference::Provider;
use std::collections::HashMap;

fn brain(d: &std::path::Path) -> Brain {
    let mut c = Config { timezone: "Europe/Paris".into(), language: "fr".into(), ..Default::default() };
    c.calendar.enabled = false;
    c.mail.watch = vec![MailWatch {
        name: "employer".into(),
        from: vec!["corp.example".into()],
        summary_mode: "local".into(),
        ..Default::default()
    }];
    // Tuesday 8 December 2026, 07:30 in Paris.
    Brain::open_with(d, c, Provider::None, Utc.with_ymd_and_hms(2026, 12, 8, 6, 30, 0).unwrap()).unwrap()
}

fn read(b: &Brain, route: &str) -> serde_json::Value {
    api_web::read(b, route, &HashMap::new()).unwrap().unwrap()
}

#[test]
fn today_gives_the_important_items_the_agenda_and_mail_as_counts() {
    let d = tempfile::tempdir().unwrap();
    let b = brain(d.path());
    b.conn
        .execute_batch(
            "INSERT INTO cal_events(account, calendar, cal_id, event_id, title, location, start, end, all_day, kind, seen_at) VALUES
              ('perso','Cours','c','e1','Cours de maths','Amphi A','2026-12-08T07:00:00Z','2026-12-08T08:45:00Z',0,'course','x'),
              ('perso','Éval','c','e2','Partiel de thermodynamique','Salle B12','2026-12-08T09:00:00Z','2026-12-08T11:00:00Z',0,'exam','x');
             INSERT INTO tasks(title, norm, status, kind, due, origin, created_at, updated_at) VALUES
              ('Rendre le rapport de TP','rendre le rapport de tp','open','task','2026-12-08','user','x','x'),
              ('Réviser la thermodynamique','reviser la thermodynamique','open','task','2026-12-07','user','x','x');
             INSERT INTO messages(account, source, ext_id, direction, sender, subject, received_at, status, summary,
                sensitive, fetched_at, category, importance, action)
             VALUES ('perso','gmail','m1','in','Club <club@example.org>','Sortie samedi','2026-12-08T05:00:00Z',
                'done',NULL,0,'x','asso','normal',NULL),
                    ('perso','gmail','m2','in','Scolarité <s@school.example>','Dossier','2026-12-08T04:00:00Z',
                'done',NULL,0,'x','ecole','normal','Envoyer le dossier');",
        )
        .unwrap();
    let t = read(&b, "today");
    assert_eq!(t["date"], "2026-12-08");
    let important = t["important"].as_array().unwrap();
    assert!(important.iter().any(|i| i["title"] == "Partiel de thermodynamique" && i["kind"] == "évaluation"));
    assert!(important.iter().any(|i| i["start"] == "10:00"), "local times: {important:?}");
    let agenda = t["agenda"].as_array().unwrap();
    assert_eq!(agenda[0]["title"], "Cours de maths");
    assert_eq!(agenda[0]["start"], "08:00");
    let deadlines = t["deadlines"].as_array().unwrap();
    assert!(deadlines.iter().any(|x| x["title"] == "Réviser la thermodynamique" && x["late"] == true));
    // Mail: counts and actions, never the mail (no subject, no sender).
    let mail = &t["mail"];
    assert_eq!(mail["total"], 2);
    assert_eq!(mail["requests"][0]["action"], "Envoyer le dossier");
    let text = mail.to_string();
    assert!(!text.contains("Sortie samedi") && !text.contains("club@example.org"), "{text}");
    assert!(t["note"].is_null());
}

#[test]
fn evening_lists_what_waits_for_the_user() {
    let d = tempfile::tempdir().unwrap();
    let b = brain(d.path());
    b.conn
        .execute(
            "INSERT INTO tasks(title, norm, status, kind, due, origin, created_at, updated_at)
             VALUES ('Préparer la réunion','preparer la reunion','proposed','task','2026-12-10','llm','x','x')",
            [],
        )
        .unwrap();
    let e = read(&b, "evening");
    let proposed = e["proposed"].as_array().unwrap();
    assert_eq!(proposed[0]["title"], "Préparer la réunion");
    assert_eq!(proposed[0]["version"].as_str().unwrap().len(), 64);
    assert_eq!(e["plan"]["version"].as_str().unwrap().len(), 64);
    assert_eq!(e["drafts"].as_array().unwrap().len(), 0);
    assert_eq!(e["auto"]["after"], 7);
    assert!(e["synthesis"].is_null());
}

#[test]
fn objectives_show_each_milestone_with_its_task() {
    let d = tempfile::tempdir().unwrap();
    let b = brain(d.path());
    let dir = b.vault().join("objectifs");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("certif.md"),
        "---\nobjectif: Certification de langue\nechéance: 2027-03-15\nprojet: Langues\n---\n# Certif\n\n\
         ## Jalons\n\n- [ ] S'inscrire à l'examen 2026-12-20\n- [x] Choisir le centre\n- [ ] Examen blanc\n",
    )
    .unwrap();
    std::fs::write(dir.join("flou.md"), "---\nobjectif: Projet flou\nechéance: printemps 2027\n---\n").unwrap();
    second_brain::ingest::ingest_all(&b).unwrap();
    let o = read(&b, "objectives");
    let goals = o["goals"].as_array().unwrap();
    assert_eq!(goals[0]["name"], "Certification de langue");
    assert_eq!(goals[0]["due"], "2027-03-15");
    assert_eq!((goals[0]["done"].as_i64(), goals[0]["total"].as_i64()), (Some(1), Some(3)));
    let m = goals[0]["milestones"].as_array().unwrap();
    assert_eq!(m[0]["due"], "2026-12-20");
    assert!(m[0]["task"].is_i64(), "{m:?}");
    assert_eq!(m[1]["status"], "done");
    assert_eq!(m[2]["due"], "2027-03-15", "an undated milestone takes the goal's date");
    assert_eq!(goals[1]["name"], "Projet flou");
    assert!(goals[1]["due"].is_null());
    assert_eq!(goals[1]["written_due"], "printemps 2027");
}
