//! No task for an event already in the calendars; the suggestion queue stays
//! short. No network, no model; fictitious data.

use chrono::{TimeZone, Utc};
use second_brain::Brain;
use second_brain::agendas::dedup;
use second_brain::config::{Config, MailCategory};
use second_brain::inference::Provider;

/// Sunday 2026-12-06, 10:00 in Paris.
fn brain(d: &std::path::Path) -> Brain {
    let mut c = Config { timezone: "Europe/Paris".into(), ..Default::default() };
    c.calendar.enabled = false;
    c.mail.categories = vec![MailCategory { id: "lists".into(), suggest: false, ..Default::default() }];
    c.mail.skip_suggestions = vec!["trade fair".into()];
    Brain::open_with(d, c, Provider::None, Utc.with_ymd_and_hms(2026, 12, 6, 9, 0, 0).unwrap()).unwrap()
}

fn event(b: &Brain, id: &str, title: &str, start: &str, end: &str) {
    b.conn
        .execute(
            "INSERT INTO cal_events(account, calendar, cal_id, event_id, title, start, end, kind, seen_at)
             VALUES ('school', 'primary', 'c1', ?1, ?2, ?3, ?4, 'school', '2026-12-06T09:00:00Z')",
            rusqlite::params![id, title, start, end],
        )
        .unwrap();
}

fn task(b: &Brain, title: &str, kind: &str, due: &str) -> i64 {
    b.conn
        .execute(
            "INSERT INTO tasks(kind, title, norm, status, due, origin, created_at, updated_at)
             VALUES (?1, ?2, ?2, 'open', ?3, 'journal', '2026-12-06T09:00:00Z', '2026-12-06T09:00:00Z')",
            rusqlite::params![kind, title, due],
        )
        .unwrap();
    b.conn.last_insert_rowid()
}

fn status(b: &Brain, id: i64) -> String {
    b.conn.query_row("SELECT status FROM tasks WHERE id=?1", [id], |r| r.get(0)).unwrap()
}

#[test]
fn an_event_in_the_calendar_cancels_its_task_not_the_preparation() {
    let d = tempfile::tempdir().unwrap();
    let b = brain(d.path());
    // Monday 19:00 Paris, typo in the calendar title.
    event(&b, "e1", "entretient board", "2026-12-07T18:00:00Z", "2026-12-07T19:00:00Z");
    event(&b, "e0", "Rdv entre Agency et Sam", "2026-12-07T13:00:00Z", "2026-12-07T14:00:00Z");
    event(&b, "e2", "[Club] Design workshop", "2026-12-09T20:00:00Z", "2026-12-09T21:30:00Z");
    let interview = task(&b, "Entretien de candidature au local (19h)", "task", "2026-12-07");
    let prep = task(&b, "Préparer mes réponses pour l'entretien", "task", "2026-12-07");
    let workshop = task(&b, "Atelier design (Club, 21h-22h30)", "deadline", "2026-12-09");
    let other_day = task(&b, "Entretien de suivi", "task", "2026-12-08");
    let wrong_hour = task(&b, "Entretien 8h", "task", "2026-12-07");
    let no_hour = task(&b, "Entretien de candidature au local", "task", "2026-12-07");

    let lines = dedup::cancel_covered_tasks(&b).unwrap();
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert_eq!(status(&b, no_hour), "cancelled");
    assert_eq!(status(&b, interview), "cancelled");
    assert_eq!(status(&b, workshop), "cancelled");
    assert_eq!(status(&b, prep), "open");
    assert_eq!(status(&b, other_day), "open");
    assert_eq!(status(&b, wrong_hour), "open");

    // Undoable.
    let last: i64 = b.conn.query_row("SELECT max(id) FROM actions", [], |r| r.get(0)).unwrap();
    second_brain::actions::undo(&b.conn, last).unwrap();
    assert_eq!(status(&b, workshop), "open");
}

#[test]
fn a_task_named_after_an_event_of_its_day_is_cancelled() {
    let d = tempfile::tempdir().unwrap();
    let b = brain(d.path());
    // All-day event on Saturday 2027-01-09 in Paris.
    event(&b, "e1", "SUMMIT 26", "2027-01-08T23:00:00Z", "2027-01-10T23:00:00Z");
    event(&b, "e2", "Lab", "2027-01-09T08:00:00Z", "2027-01-09T10:00:00Z");
    let named = task(&b, "Summit26 in Lyon", "task", "2027-01-09");
    let prep = task(&b, "Prepare Summit26", "task", "2027-01-09");
    let before = task(&b, "Summit26 exercises before the weekend", "task", "2027-01-08");
    let course = task(&b, "Lab report", "task", "2027-01-09");

    let lines = dedup::cancel_covered_tasks(&b).unwrap();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(status(&b, named), "cancelled");
    assert_eq!(status(&b, prep), "open");
    assert_eq!(status(&b, before), "open");
    assert_eq!(status(&b, course), "open");
}

#[test]
fn the_suggestion_queue_keeps_only_what_needs_an_answer() {
    let d = tempfile::tempdir().unwrap();
    let b = brain(d.path());
    event(&b, "e1", "[Club] Design workshop", "2026-12-09T20:00:00Z", "2026-12-09T21:30:00Z");
    let mail = |id: i64, cat: &str, received: &str| {
        b.conn
            .execute(
                "INSERT INTO messages(id, account, source, ext_id, direction, sender, recipients, subject, received_at, status, category, fetched_at)
                 VALUES (?1, 'school', 'gmail', ?2, 'in', 'a@school.example', '', 's', ?3, 'done', ?4, ?3)",
                rusqlite::params![id, format!("x{id}"), received, cat],
            )
            .unwrap();
    };
    mail(1, "courses", "2026-12-05T10:00:00Z");
    mail(2, "lists", "2026-12-05T10:00:00Z");
    mail(3, "courses", "2026-10-01T10:00:00Z");
    mail(4, "newsletter", "2026-12-05T10:00:00Z");
    let sug = |mail: i64, item: &str| {
        b.conn
            .execute(
                "INSERT INTO mail_suggestions(message_id, item, created_at) VALUES (?1, ?2, '2026-12-05T10:00:00Z')",
                rusqlite::params![mail, item],
            )
            .unwrap();
    };
    let t = |title: &str, due: Option<&str>| {
        serde_json::json!({"t":"task","b":1,"title":title,"due":due,"proj":null}).to_string()
    };
    sug(1, &t("Send the report", Some("2026-12-10"))); // kept
    sug(1, &t("Hand in the form", None)); // kept (recent mail)
    sug(1, &t("Answer before Friday", Some("2026-12-01"))); // past
    sug(2, &t("Fill in the survey", None)); // category without suggestions
    sug(3, &t("Register for the club", None)); // mail too old
    sug(4, &t("Verify your address", None)); // newsletter
    sug(1, &t("Staff the trade fair stand", None)); // topic set aside
    sug(1, &serde_json::json!({"t":"deadline","b":1,"title":"Design workshop (Club)","date":"2026-12-09"}).to_string()); // in calendar

    let n = second_brain::mail::expire_suggestions(&b).unwrap();
    assert_eq!(n, 6);
    let left: Vec<String> = second_brain::mail::suggestions(&b).unwrap().iter().map(|s| s.describe()).collect();
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(left.iter().any(|s| s.contains("Send the report")));
}
