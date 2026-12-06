//! Reads and capture of the web app's API (no network, no model). Fictitious data.

use base64::Engine;
use chrono::{TimeZone, Utc};
use second_brain::Brain;
use second_brain::api_web::{self, Attachment, Capture};
use second_brain::config::Config;
use second_brain::inference::Provider;

fn brain(d: &std::path::Path) -> Brain {
    let mut c = Config { timezone: "Europe/Paris".into(), ..Default::default() };
    c.calendar.enabled = false;
    Brain::open_with(d, c, Provider::None, Utc.with_ymd_and_hms(2026, 12, 7, 8, 0, 0).unwrap()).unwrap()
}

fn note(id: &str, text: &str) -> Capture {
    Capture { id: id.into(), text: text.into(), created_at: None, attachments: vec![] }
}

#[test]
fn a_note_is_one_new_file_written_once() {
    let d = tempfile::tempdir().unwrap();
    let b = brain(d.path());
    let id = "6f1c2a9e-0b7d-4e3a-9c1f-2d4b6a8e0c11";
    let (path, new) = api_web::capture(&b, &note(id, "Call the library about the book")).unwrap();
    assert!(new);
    assert!(path.starts_with("journal/inbox/2026-12-07-web-"));
    let text = std::fs::read_to_string(b.vault().join(&path)).unwrap();
    assert!(text.contains("Call the library about the book"));
    // Sent again by the offline queue: same file, not rewritten.
    let (again, new) = api_web::capture(&b, &note(id, "changed")).unwrap();
    assert_eq!((again.as_str(), new), (path.as_str(), false));
    assert!(!std::fs::read_to_string(b.vault().join(&path)).unwrap().contains("changed"));
}

#[test]
fn attachments_are_kept_next_to_the_note_with_safe_names() {
    let d = tempfile::tempdir().unwrap();
    let b = brain(d.path());
    let data = base64::engine::general_purpose::STANDARD.encode(b"\x89PNG fake");
    let c = Capture {
        id: "a1b2c3d4e5f6a7b8".into(),
        text: String::new(),
        created_at: None,
        attachments: vec![Attachment { name: "../../evil name.png".into(), mime: "image/png".into(), data }],
    };
    let (path, _) = api_web::capture(&b, &c).unwrap();
    let text = std::fs::read_to_string(b.vault().join(&path)).unwrap();
    assert!(text.contains("![evil_name.png](../attachments/a1b2c3d4e5f6/evil_name.png)"), "{text}");
    assert!(b.vault().join("journal/attachments/a1b2c3d4e5f6/evil_name.png").is_file());
}

#[test]
fn bad_notes_are_refused() {
    let d = tempfile::tempdir().unwrap();
    let b = brain(d.path());
    assert!(api_web::capture(&b, &note("../../etc", "x")).is_err());
    assert!(api_web::capture(&b, &note("abcdefgh12", "   ")).is_err());
}

#[test]
fn the_week_lists_events_with_their_calendar() {
    let d = tempfile::tempdir().unwrap();
    let b = brain(d.path());
    b.conn
        .execute(
            "INSERT INTO busy(source, start, end, title) VALUES ('agenda:school/Courses', '2026-12-08T09:00:00Z', '2026-12-08T11:00:00Z', 'Maths')",
            [],
        )
        .unwrap();
    let v = api_web::read(&b, "week", &Default::default()).unwrap().unwrap();
    let items = v["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["calendar"], "school/Courses");
    assert_eq!(items[0]["title"], "Maths");
    assert!(api_web::read(&b, "unknown", &Default::default()).unwrap().is_none());
    let r = api_web::read(&b, "review", &Default::default()).unwrap().unwrap();
    assert!(r["proposals"].as_array().unwrap().is_empty());
}

#[test]
fn knowledge_is_a_tree_with_totals_and_details() {
    let d = tempfile::tempdir().unwrap();
    let b = brain(d.path());
    let now = "2026-12-07T08:00:00Z";
    for (id, kind, name) in [(1, "area", "Engineering"), (2, "theme", "Testing"), (3, "project", "Course project")] {
        b.conn
            .execute(
                "INSERT INTO entities(id, kind, name, norm, created_at, updated_at) VALUES (?1, ?2, ?3, ?3, ?4, ?4)",
                rusqlite::params![id, kind, name, now],
            )
            .unwrap();
    }
    for (src, dst, rel) in [(2, 1, "in_area"), (3, 2, "in_theme")] {
        b.conn
            .execute(
                "INSERT INTO links(src, dst, relation, created_at) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![src, dst, rel, now],
            )
            .unwrap();
    }
    for (id, ent, text) in [(1, 3, "End-to-end tests run in CI"), (2, 2, "Prefer small tests")] {
        b.conn
            .execute(
                "INSERT INTO memories(id, kind, content, norm_hash, status, recorded_at, origin) VALUES (?1, 'knowledge', ?2, ?2, 'active', ?3, 'user')",
                rusqlite::params![id, text, now],
            )
            .unwrap();
        b.conn.execute("INSERT INTO memory_entities(memory_id, entity_id) VALUES (?1, ?2)", [id, ent]).unwrap();
    }
    let v = api_web::read(&b, "knowledge", &Default::default()).unwrap().unwrap();
    let area = v["nodes"].as_array().unwrap().iter().find(|n| n["id"] == 1).unwrap().clone();
    assert_eq!((area["count"].as_i64(), area["total"].as_i64()), (Some(0), Some(2)));
    let q = [("entity".to_string(), "2".to_string())].into_iter().collect();
    let t = api_web::read(&b, "knowledge", &q).unwrap().unwrap();
    assert_eq!(t["memories"].as_array().unwrap().len(), 2);
    assert_eq!(t["children"][0]["name"], "Course project");
    assert_eq!(t["parents"][0]["name"], "Engineering");
}
