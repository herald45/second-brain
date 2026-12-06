//! Calendars of connected accounts with a fake Google API (no network).
//! All names and events are fictitious.

use chrono::{DateTime, Duration, TimeZone, Utc};
use second_brain::Brain;
use second_brain::agendas::{self, AgendaApi, Ev, FakeAgenda};
use second_brain::config::{AccountConfig, CalendarSource, Config};
use second_brain::inference::Provider;
use second_brain::planner;

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 7, 8, 0, 0).unwrap()
}

fn cal(account: &str, name: &str, kind: &str, titles: bool) -> CalendarSource {
    CalendarSource { account: account.into(), name: name.into(), kind: kind.into(), titles, edit: false }
}

fn cfg() -> Config {
    let mut c = Config { timezone: "Europe/Paris".into(), ..Default::default() };
    c.calendar.enabled = false;
    let acct = |id: &str| AccountConfig { id: id.into(), services: vec!["calendar".into()], ..Default::default() };
    c.accounts = vec![acct("school"), acct("work")];
    c.calendars = vec![
        cal("school", "Courses", "course", true),
        cal("school", "Exams", "exam", true),
        cal("work", "Employer", "work", false),
    ];
    c
}

fn ev(id: &str, title: &str, day: u32, h: u32, len_h: i64) -> Ev {
    let start = Utc.with_ymd_and_hms(2026, 12, day, h, 0, 0).unwrap();
    Ev {
        id: id.into(),
        series_id: None,
        title: title.into(),
        location: None,
        start,
        end: start + Duration::hours(len_h),
        all_day: false,
        busy: true,
        cancelled: false,
        updated: None,
    }
}

fn setup() -> (FakeAgenda, FakeAgenda) {
    let school = FakeAgenda::with(&[("me@school", "me@school"), ("c-courses", "Courses"), ("c-exams", "Exams")]);
    school.put("c-courses", ev("m1", "Maths", 8, 7, 2));
    school.put("c-courses", ev("p1", "Physics", 9, 13, 2));
    let mut free = ev("f1", "Library open", 9, 8, 8);
    free.busy = false;
    school.put("c-courses", free);
    let mut day = ev("d1", "Report due", 10, 0, 24);
    day.all_day = true;
    school.put("c-exams", day);
    let work = FakeAgenda::with(&[("me@work", "me@work"), ("c-emp", "Employer")]);
    work.put("c-emp", ev("w1", "Confidential meeting", 8, 13, 3));
    (school, work)
}

fn run(brain: &Brain, school: &FakeAgenda, work: &FakeAgenda) -> agendas::SyncReport {
    agendas::sync(brain, &|id| match id {
        "school" => Some(school as &dyn AgendaApi),
        "work" => Some(work as &dyn AgendaApi),
        _ => None,
    })
    .unwrap()
}

fn busy(brain: &Brain) -> Vec<(String, Option<String>)> {
    planner::busy_between(brain, now() - Duration::days(2), now() + Duration::days(60))
        .unwrap()
        .into_iter()
        .map(|(iv, t)| (iv.start.format("%d %H").to_string(), t))
        .collect()
}

#[test]
fn every_calendar_is_busy_time_and_busy_only_keeps_no_title() {
    let d = tempfile::tempdir().unwrap();
    let brain = Brain::open_with(d.path(), cfg(), Provider::None, now()).unwrap();
    let (school, work) = setup();
    let r = run(&brain, &school, &work);
    assert!(r.calendars.iter().all(|c| c.error.is_none()), "{:?}", r.calendars);
    assert!(r.busy_changed);
    assert!(r.changes.is_empty(), "first read records no change");
    // Free events and all-day events do not block time.
    assert_eq!(
        busy(&brain),
        vec![
            ("08 07".to_string(), Some("Maths".to_string())),
            ("08 13".to_string(), None),
            ("09 13".to_string(), Some("Physics".to_string())),
        ]
    );
    // Titles of the busy-only calendar are never stored anywhere.
    let leaked: i64 = brain
        .conn
        .query_row("SELECT count(*) FROM cal_events WHERE title LIKE '%Confidential%'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(leaked, 0);
    let evs = agendas::events_between(&brain, now() - Duration::days(1), now() + Duration::days(7)).unwrap();
    assert_eq!(evs.len(), 4);
    assert!(evs.iter().any(|e| e.kind == "exam" && e.all_day));
    // Nothing changed: nothing rewritten.
    assert!(!run(&brain, &school, &work).busy_changed);
}

#[test]
fn moved_renamed_new_and_cancelled_events_are_recorded() {
    let d = tempfile::tempdir().unwrap();
    let brain = Brain::open_with(d.path(), cfg(), Provider::None, now()).unwrap();
    let (school, work) = setup();
    run(&brain, &school, &work);

    school.put("c-courses", ev("m1", "Maths", 8, 9, 2)); // moved
    school.put("c-courses", ev("p1", "Physics (room change)", 9, 13, 2)); // renamed
    school.put("c-courses", ev("n1", "Extra session", 11, 7, 1)); // new
    school.remove("c-exams", "d1"); // deleted
    let mut far = ev("x1", "Chemistry", 9, 7, 1);
    school.put("c-courses", far.clone());
    run(&brain, &school, &work);
    // Moved out of the window: reported as moved, not cancelled.
    far.start = now() + Duration::days(120);
    far.end = far.start + Duration::hours(1);
    school.put("c-courses", far);
    let r = run(&brain, &school, &work);

    let all = agendas::changes_since(&brain, now() - Duration::days(1)).unwrap();
    let kinds: Vec<(String, String)> = all.iter().map(|c| (c.change.clone(), c.event_id.clone())).collect();
    assert!(kinds.contains(&("moved".into(), "m1".into())), "{kinds:?}");
    assert!(kinds.contains(&("renamed".into(), "p1".into())));
    assert!(kinds.contains(&("new".into(), "n1".into())));
    assert!(kinds.contains(&("cancelled".into(), "d1".into())));
    assert_eq!(r.changes.len(), 1);
    assert_eq!((r.changes[0].change.as_str(), r.changes[0].event_id.as_str()), ("moved", "x1"));
    let line = agendas::change_line(&brain, &all[0]);
    assert!(line.starts_with("moved: Maths (Courses) 08/12 08:00 -> 08/12 10:00"), "{line}");
    // The planner sees the new time.
    assert!(busy(&brain).contains(&("08 09".to_string(), Some("Maths".to_string()))));
}

#[test]
fn errors_stay_per_calendar_and_removed_calendars_free_their_time() {
    let d = tempfile::tempdir().unwrap();
    let mut c = cfg();
    c.calendars.push(cal("school", "Missing", "other", true));
    let brain = Brain::open_with(d.path(), c, Provider::None, now()).unwrap();
    let (school, work) = setup();
    let r = run(&brain, &school, &work);
    let missing = r.calendars.iter().find(|c| c.name == "Missing").unwrap();
    assert!(missing.error.as_deref().unwrap().contains("no calendar named"));
    assert!(r.calendars.iter().filter(|c| c.error.is_none()).count() == 3);

    // Account not connected: reported, the rest still read.
    let r = agendas::sync(&brain, &|id| (id == "school").then_some(&school as &dyn AgendaApi)).unwrap();
    assert!(
        r.calendars.iter().find(|c| c.account == "work").unwrap().error.as_deref().unwrap().contains("not connected")
    );
    assert_eq!(busy(&brain).len(), 3, "a failed calendar keeps its last busy time");

    // Calendar removed from the config: its busy time goes away.
    let mut c = cfg();
    c.calendars.retain(|c| c.account != "work");
    drop(brain);
    let brain = Brain::open_with(d.path(), c, Provider::None, now()).unwrap();
    let r = run(&brain, &school, &work);
    assert!(r.busy_changed);
    assert!(busy(&brain).iter().all(|(_, t)| t.is_some()));
}
