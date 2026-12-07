//! Evening recap from fictitious data (no network, no model).

use chrono::{TimeZone, Utc};
use second_brain::Brain;
use second_brain::config::Config;
use second_brain::inference::Provider;

fn brain(d: &std::path::Path) -> Brain {
    let mut c = Config { timezone: "Europe/Paris".into(), language: "fr".into(), ..Default::default() };
    c.calendar.enabled = false;
    // Tuesday 8 December 2026, 22:00 in Paris.
    Brain::open_with(d, c, Provider::None, Utc.with_ymd_and_hms(2026, 12, 8, 21, 0, 0).unwrap()).unwrap()
}

#[allow(clippy::too_many_arguments)]
fn mail(
    b: &Brain,
    id: &str,
    received: &str,
    direction: &str,
    status: &str,
    category: &str,
    importance: &str,
    watch: Option<&str>,
    sensitive: bool,
    summary: Option<&str>,
    action: Option<(&str, &str)>,
) {
    b.conn
        .execute(
            "INSERT INTO messages(account, source, ext_id, direction, sender, subject, received_at, status,
                summary, sensitive, fetched_at, category, importance, watch, alert, action, action_due)
             VALUES ('perso','gmail',?1,?2,'Someone <a@example.org>',?3,?4,?5,?6,?7,?4,?8,?9,?10,?11,?12,?13)",
            rusqlite::params![
                id,
                direction,
                format!("Subject {id}"),
                received,
                status,
                summary,
                sensitive as i64,
                category,
                importance,
                watch,
                watch.is_some() as i64,
                action.map(|a| a.0),
                action.map(|a| a.1),
            ],
        )
        .unwrap();
}

#[test]
fn recap_covers_mail_calendar_tomorrow_and_what_to_prepare() {
    let d = tempfile::tempdir().unwrap();
    let b = brain(d.path());
    let today = "2026-12-08T10:00:00Z";
    mail(
        &b,
        "m1",
        today,
        "in",
        "done",
        "school",
        "normal",
        None,
        false,
        Some("Exam room changed to B12"),
        Some(("check the new room", "2026-12-10")),
    );
    mail(
        &b,
        "m7",
        "2026-12-07T10:00:00Z",
        "in",
        "done",
        "school",
        "normal",
        None,
        false,
        Some("Optional workshop"),
        Some(("sign up for the workshop", "2026-12-10")),
    );
    b.conn
        .execute(
            "INSERT INTO mail_suggestions(message_id, item, status, created_at)
             SELECT id, '{}', 'rejected', 'x' FROM messages WHERE ext_id='m7'",
            [],
        )
        .unwrap();
    mail(&b, "m2", today, "in", "done", "newsletter", "low", None, false, Some("Weekly deals"), None);
    mail(&b, "m3", today, "in", "done", "private", "normal", None, true, Some("Very private details"), None);
    mail(&b, "m4", today, "in", "done", "employer", "normal", Some("employer"), false, None, None);
    mail(&b, "m5", today, "in", "pending", "other", "normal", None, false, None, None);
    mail(&b, "m6", today, "out", "skipped", "school", "normal", None, false, None, None);
    mail(&b, "old", "2026-12-01T10:00:00Z", "in", "done", "school", "normal", None, false, Some("Last week"), None);

    b.conn
        .execute_batch(
            "INSERT INTO cal_events(account, calendar, cal_id, event_id, title, location, start, end, all_day, kind, seen_at)
             VALUES ('perso','Cours','c','e1','Quantum computing (TP)','Room 215','2026-12-09T07:00:00Z','2026-12-09T09:00:00Z',0,'course','x'),
                    ('perso','Cours','c','e2','Next week class','A1','2026-12-15T07:00:00Z','2026-12-15T09:00:00Z',0,'course','x');
             INSERT INTO cal_changes(account, calendar, event_id, change, title, old_start, new_start, seen_at)
             VALUES ('perso','Cours','e3','moved','Virtual reality (TD)','2026-12-10T13:15:00Z','2026-12-11T13:15:00Z','2026-12-08T12:00:00Z'),
                    ('perso','Cours','e4','new','Yesterday change',NULL,'2026-12-12T09:00:00Z','2026-12-07T12:00:00Z');
             INSERT INTO tasks(title, norm, status, due, origin, created_at, updated_at)
             VALUES ('Send the report','send the report','open','2026-12-09','user','x','x'),
                    ('Late form','late form','open','2026-12-05','user','x','x'),
                    ('Far away','far away','open','2026-12-30','user','x','x'),
                    ('Already done','already done','done','2026-12-09','user','x','x');",
        )
        .unwrap();

    let md = second_brain::evening::render(&b, b.today()).unwrap();
    println!("{md}");
    assert!(md.starts_with("# Récap du soir - mardi 8 décembre"));
    assert!(md.contains("Reçus : 5 (perso 5) · envoyés : 1"), "the out mail and last week's are apart");
    assert!(md.contains("1 pas encore lus"));
    assert!(md.contains("[school] Exam room changed to B12 → check the new room (pour le 10/12)"));
    assert!(!md.contains("Weekly deals"), "newsletters are left out");
    assert!(!md.contains("Very private"), "sensitive mail never shows its summary");
    assert!(!md.contains("Last week"));
    // Watched sender in local mode: an alert with sender and subject, nothing else.
    assert!(md.contains("## Alertes") && md.contains("Subject m4"));
    assert!(md.contains("déplacé · Virtual reality (TD) [perso/Cours] · 10/12 14:15 → 11/12 14:15"));
    assert!(!md.contains("Yesterday change"));
    assert!(
        md.contains("## Demain (mercredi 9 décembre)\n- 08:00-10:00 Quantum computing (TP) · Room 215 [perso/Cours]")
    );
    assert!(!md.contains("Next week class"));
    assert!(md.contains("09/12 · #1 Send the report"));
    assert!(md.contains("Late form · en retard"));
    assert!(md.contains("10/12 · check the new room [school] (mail)"));
    assert!(!md.contains("sign up for the workshop"), "a rejected suggestion is not wanted");
    assert!(!md.contains("Far away") && !md.contains("Already done"));

    let (p, _) = second_brain::evening::generate(&b, b.today()).unwrap();
    assert!(p.ends_with("summaries/evening/2026-12-08.md") && p.exists());
}

#[test]
fn quiet_day_says_so() {
    let d = tempfile::tempdir().unwrap();
    let b = brain(d.path());
    let md = second_brain::evening::render(&b, b.today()).unwrap();
    assert!(md.contains("Aucun mail aujourd'hui."));
    assert!(md.contains("Aucun changement."));
    assert!(md.contains("Rien dans les agendas."));
    assert!(md.contains("Rien d'urgent."));
    assert!(!md.contains("## À valider"));
}

#[test]
fn old_pad_time_key_still_sets_the_evening_time() {
    let c: Config = toml::from_str("[autonomy]\npad_time = \"22:00\"\n").unwrap();
    assert_eq!(c.autonomy.evening_time, "22:00");
    assert!(c.autonomy.evening_llm);
}
