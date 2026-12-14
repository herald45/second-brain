//! Routines (sport, languages…) placed by the planner before tasks, with a fake
//! calendar (no network, no model). All data is fictitious.

use chrono::{DateTime, Datelike, Duration, TimeZone, Timelike, Utc};
use second_brain::Brain;
use second_brain::calendar::{self, Backend, FakeCal};
use second_brain::config::{Config, RoutineConfig};
use second_brain::inference::Provider;
use second_brain::planner::{self, Iv};
use second_brain::tasks;
use std::cell::RefCell;

/// Monday 2026-12-07, 09:00 in Paris.
fn monday() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 7, 8, 0, 0).unwrap()
}

fn cfg() -> Config {
    let mut c = Config { timezone: "Europe/Paris".into(), ..Default::default() };
    c.calendar.enabled = false;
    c.schedule.work_hours = vec!["daily 10:00-21:00".into()];
    c.schedule.protected = vec!["sun 08:00-13:00".into()];
    c.schedule.max_focus_minutes_per_day = 600;
    c.routines = vec![
        RoutineConfig {
            name: "Sport".into(),
            per_week: 3,
            minutes: 90,
            rest_days: 1,
            hours: vec!["daily 17:00-21:00".into()],
            ..Default::default()
        },
        RoutineConfig { name: "Language".into(), per_day: 1, minutes: 30, ..Default::default() },
    ];
    c
}

/// Paris local time on December `day`.
fn at(day: u32, h: u32, m: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, day, h - 1, m, 0).unwrap()
}

fn add_busy(b: &Brain, from: DateTime<Utc>, to: DateTime<Utc>, title: &str) {
    b.conn
        .execute(
            "INSERT INTO busy(source, start, end, title) VALUES ('agenda:x/Courses', ?1, ?2, ?3)",
            rusqlite::params![second_brain::util::ts(from), second_brain::util::ts(to), title],
        )
        .unwrap();
}

fn local_day(b: &Brain, iv: &Iv) -> chrono::NaiveDate {
    b.local(iv.start).date_naive()
}

fn of(diff: &planner::PlanDiff, name: &str) -> Vec<Iv> {
    diff.routine_create.iter().filter(|(n, _)| n == name).map(|(_, iv)| *iv).collect()
}

#[test]
fn routines_fill_the_week_around_busy_time_and_stay_stable() {
    let d = tempfile::tempdir().unwrap();
    let b = Brain::open_with(d.path(), cfg(), Provider::None, monday()).unwrap();
    // Courses Monday to Friday 10:00-18:00; an evening event on Wednesday.
    for day in 7..=11 {
        add_busy(&b, at(day, 10, 0), at(day, 18, 0), "Courses");
    }
    add_busy(&b, at(9, 18, 0), at(9, 21, 0), "Evening event");

    let diff = planner::compute(&b).unwrap();
    let sport = of(&diff, "Sport");
    let lang = of(&diff, "Language");
    assert_eq!(sport.len(), 3, "{:?}", diff.routine_shortfall);
    // One per day, Monday to Sunday, except Wednesday which is full: reported.
    assert_eq!(lang.len(), 6);
    assert!(lang.iter().all(|iv| local_day(&b, iv).weekday() != chrono::Weekday::Wed));
    assert!(diff.routine_shortfall.iter().any(|(n, d, _)| n == "Language" && d.weekday() == chrono::Weekday::Wed));
    let busy = planner::busy_between(&b, monday(), monday() + Duration::days(8)).unwrap();
    let all: Vec<Iv> = sport.iter().chain(&lang).copied().collect();
    for (i, iv) in all.iter().enumerate() {
        assert!(busy.iter().all(|(x, _)| !x.overlaps(iv)), "{iv:?} over busy time");
        assert!(all[i + 1..].iter().all(|o| !o.overlaps(iv)), "{iv:?} overlaps");
        let l = b.local(iv.start);
        assert!(l.hour() >= 10 && b.local(iv.end).hour() <= 21, "{l} outside the hours");
        assert!(!(l.weekday() == chrono::Weekday::Sun && l.hour() < 13), "{l} in protected time");
    }
    // Sport: 90 minutes, between 17:00 and 21:00, never on two days in a row, not on Wednesday.
    let mut days: Vec<_> = sport.iter().map(|iv| local_day(&b, iv)).collect();
    days.sort();
    assert!(days.windows(2).all(|w| (w[1] - w[0]).num_days() >= 2), "{days:?}");
    assert!(sport.iter().all(|iv| iv.minutes() == 90 && b.local(iv.start).hour() >= 17));
    assert!(days.iter().all(|d| d.weekday() != chrono::Weekday::Wed));

    // Applying, then planning again: nothing more.
    planner::apply(&b, &diff, "user").unwrap();
    let again = planner::compute(&b).unwrap();
    assert!(again.routine_create.is_empty() && again.routine_cancel.is_empty(), "{again:?}");
    assert!(planner::agenda_text(&b, monday().date_naive()).unwrap().contains("Language (routine)"));

    // The next day: Monday's blocks count as done, the week still has 3 sport blocks.
    let tuesday = monday() + Duration::days(1);
    drop(b);
    let b = Brain::open_with(d.path(), cfg(), Provider::None, tuesday).unwrap();
    let diff = planner::compute(&b).unwrap();
    assert!(!diff.routine_done.is_empty());
    // The new eighth day is next Monday, the start of another week.
    let next_week = Utc.with_ymd_and_hms(2026, 12, 13, 23, 0, 0).unwrap();
    assert!(
        of(&diff, "Sport").iter().all(|iv| iv.start >= next_week),
        "no extra sport this week: {:?}",
        diff.routine_create
    );
    assert_eq!(of(&diff, "Language").len(), 1, "only the new eighth day");
    planner::apply(&b, &diff, "system").unwrap();
    let done: i64 =
        b.conn.query_row("SELECT count(*) FROM routine_blocks WHERE status='done'", [], |r| r.get(0)).unwrap();
    assert!(done >= 1);
}

#[test]
fn days_already_past_are_not_reported_as_lacking_time() {
    let d = tempfile::tempdir().unwrap();
    // Saturday: two days left, sport needs 3 with a rest day between.
    let sat = monday() + Duration::days(5);
    let b = Brain::open_with(d.path(), cfg(), Provider::None, sat).unwrap();
    let diff = planner::compute(&b).unwrap();
    let next_week = Utc.with_ymd_and_hms(2026, 12, 13, 23, 0, 0).unwrap();
    assert_eq!(of(&diff, "Sport").iter().filter(|iv| iv.start < next_week).count(), 1);
    assert!(diff.routine_shortfall.iter().all(|(n, _, _)| n != "Sport"), "{:?}", diff.routine_shortfall);
}

#[test]
fn travel_time_is_booked_around_the_session() {
    let d = tempfile::tempdir().unwrap();
    let mut c = cfg();
    c.routines[0].travel_minutes = 40;
    c.routines[0].minutes = 60;
    let b = Brain::open_with(d.path(), c, Provider::None, monday()).unwrap();
    // Free from 18:00 only, until 21:00: 40 + 60 + 40 = 2h20 fits.
    for day in 7..=13 {
        add_busy(&b, at(day, 10, 0), at(day, 18, 0), "Courses");
    }
    let diff = planner::compute(&b).unwrap();
    let sport = of(&diff, "Sport");
    assert!(!sport.is_empty());
    assert!(sport.iter().all(|iv| iv.minutes() == 140), "{sport:?}");
    planner::apply(&b, &diff, "user").unwrap();
    let text = planner::agenda_text(&b, local_day(&b, &sport[0])).unwrap();
    assert!(text.contains("40 min travel each way"), "{text}");
}

#[test]
fn conflicts_removed_routines_and_tasks() {
    let d = tempfile::tempdir().unwrap();
    let b = Brain::open_with(d.path(), cfg(), Provider::None, monday()).unwrap();
    // A task due Friday, 4 hours: placed outside the routine blocks.
    tasks::add(&b, "Write report by Friday ~4h").unwrap();
    let diff = planner::compute(&b).unwrap();
    assert!(!diff.create.is_empty());
    for (_, s) in &diff.create {
        assert!(diff.routine_create.iter().all(|(_, r)| !r.overlaps(s)), "task session over a routine block");
    }
    planner::apply(&b, &diff, "user").unwrap();

    // A new event over a planned sport block: cancelled and placed again elsewhere.
    let first = planner::routine_blocks_between(&b, monday(), monday() + Duration::days(8), &["planned"])
        .unwrap()
        .into_iter()
        .find(|x| x.routine == "Sport")
        .unwrap();
    add_busy(&b, first.iv.start, first.iv.end, "Exam");
    let diff = planner::compute(&b).unwrap();
    assert_eq!(diff.routine_cancel.len(), 1);
    assert!(diff.routine_cancel[0].1.contains("calendar event"));
    let moved = of(&diff, "Sport");
    assert_eq!(moved.len(), 1);
    assert!(!moved[0].overlaps(&first.iv));
    planner::apply(&b, &diff, "user").unwrap();

    // A routine removed from the config: its future blocks go away.
    let mut c = cfg();
    c.routines.retain(|r| r.name != "Language");
    drop(b);
    let b = Brain::open_with(d.path(), c, Provider::None, monday()).unwrap();
    let diff = planner::compute(&b).unwrap();
    assert!(diff.routine_cancel.len() >= 6, "{:?}", diff.routine_cancel);
    assert!(diff.routine_cancel.iter().all(|(_, r)| r.contains("removed")));
    assert!(diff.routine_create.is_empty());
    let text = planner::diff_text(&b, &diff);
    assert!(text.contains("cancel routine block"), "{text}");
}

#[test]
fn routine_blocks_go_to_the_calendar_and_a_deleted_one_is_not_put_back() {
    let d = tempfile::tempdir().unwrap();
    let b = Brain::open_with(d.path(), cfg(), Provider::None, monday()).unwrap();
    let fake = Backend::Fake(RefCell::new(FakeCal::default()));
    calendar::sync(&b, &fake, false).unwrap();
    let diff = planner::compute(&b).unwrap();
    planner::apply(&b, &diff, "user").unwrap();
    let rep = calendar::sync(&b, &fake, true).unwrap();
    assert_eq!(rep.pushed, diff.routine_create.len());

    let blocks = planner::routine_blocks_between(&b, monday(), monday() + Duration::days(8), &["planned"]).unwrap();
    let victim = blocks.iter().find(|x| x.routine == "Sport").unwrap().clone();
    fake.delete_event("fakecal-0", victim.gcal_id.as_deref().unwrap()).unwrap();
    let rep = calendar::sync(&b, &fake, false).unwrap();
    assert_eq!(rep.user_deleted, 1);
    let diff = planner::compute(&b).unwrap();
    let sport = of(&diff, "Sport");
    assert_eq!(sport.len(), 1, "the week still wants 3: {:?}", diff.routine_shortfall);
    assert!(!sport[0].overlaps(&victim.iv), "declined slot not reused");

    // Undo of the planning cancels the created blocks.
    let created: i64 = b
        .conn
        .query_row("SELECT id FROM actions WHERE kind='routine_planned' ORDER BY id LIMIT 1", [], |r| r.get(0))
        .unwrap();
    second_brain::actions::undo(&b.conn, created).unwrap();
    let left = planner::routine_blocks_between(&b, monday(), monday() + Duration::days(8), &["planned"]).unwrap();
    assert!(left.is_empty());
}

// ---------------------------------------------------------------------------
// Blocks written in your own calendars instead of the Second Brain calendar.

use second_brain::agendas::{self, AgendaApi, FakeAgenda};
use second_brain::config::{AccountConfig, CalendarSource};

fn own_cfg() -> Config {
    let mut c = cfg();
    c.accounts = vec![AccountConfig { id: "me".into(), services: vec!["calendar".into()], ..Default::default() }];
    let cal = |name: &str, kind: &str, edit: bool| CalendarSource {
        account: "me".into(),
        name: name.into(),
        kind: kind.into(),
        titles: true,
        edit,
    };
    c.calendars = vec![cal("Sport", "sport", true), cal("Self study", "work", true), cal("Courses", "course", false)];
    c.routines[0].calendar = "me/sport".into();
    c.schedule.sessions_calendar = "me/Self study".into();
    c
}

fn fake() -> FakeAgenda {
    FakeAgenda::with(&[("me@x", "me@x"), ("c-sport", "Sport"), ("c-study", "Self study"), ("c-courses", "Courses")])
}

#[test]
fn routines_and_sessions_go_to_their_own_calendars() {
    let d = tempfile::tempdir().unwrap();
    let b = Brain::open_with(d.path(), own_cfg(), Provider::None, monday()).unwrap();
    let me = fake();
    let api_for = |a: &str| (a == "me").then_some(&me as &dyn AgendaApi);
    agendas::sync(&b, &api_for).unwrap();
    tasks::add(&b, "Revise chapter 2 by Friday").unwrap();
    // No note syntax any more: the estimate is set as `sb task edit 1 --est 120` does.
    tasks::edit(&b, 1, None, None, Some(120), None, None).unwrap();
    let diff = planner::compute(&b).unwrap();
    planner::apply(&b, &diff, "user").unwrap();

    // The Second Brain calendar only gets the routine without a calendar (Language).
    let sb = Backend::Fake(RefCell::new(FakeCal::default()));
    let rep = calendar::sync(&b, &sb, true).unwrap();
    assert_eq!(rep.pushed, of(&diff, "Language").len());

    let rep = agendas::push::push(&b, &api_for).unwrap();
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    let window = (monday(), monday() + Duration::days(8));
    let sport = me.events("c-sport", window.0, window.1).unwrap();
    let study = me.events("c-study", window.0, window.1).unwrap();
    assert_eq!(sport.len(), of(&diff, "Sport").len());
    assert!(sport.iter().all(|e| e.title == "Sport"));
    assert_eq!(study.iter().map(|e| (e.end - e.start).num_minutes()).sum::<i64>(), 120);
    assert!(study.iter().all(|e| e.title.contains("Revise chapter 2")));
    assert!(me.events("c-courses", window.0, window.1).unwrap().is_empty(), "read-only calendar untouched");
    assert_eq!(agendas::push::push(&b, &api_for).unwrap().created, 0, "written once");

    // Reading those calendars: our events are neither busy time nor changes; the plan is stable.
    let r = agendas::sync(&b, &api_for).unwrap();
    assert!(r.changes.is_empty(), "{:?}", r.changes);
    let again = planner::compute(&b).unwrap();
    assert!(again.cancel.is_empty() && again.routine_cancel.is_empty(), "{again:?}");
    assert!(again.create.is_empty() && again.routine_create.is_empty(), "{again:?}");

    // Moved in Google: the block follows. Deleted in Google: cancelled, placed elsewhere.
    let mut moved = sport[0].clone();
    moved.start += Duration::hours(1);
    moved.end += Duration::hours(1);
    me.put("c-sport", moved.clone());
    me.remove("c-sport", &sport[1].id);
    let r = agendas::sync(&b, &api_for).unwrap();
    assert!(r.busy_changed);
    let blocks = planner::routine_blocks_between(&b, window.0, window.1, &["planned"]).unwrap();
    assert!(blocks.iter().any(|x| x.iv.start == moved.start));
    let diff = planner::compute(&b).unwrap();
    let again = of(&diff, "Sport");
    assert_eq!(again.len(), 1, "{:?}", diff.routine_shortfall);
    assert!(!again[0].overlaps(&Iv { start: sport[1].start, end: sport[1].end }), "declined slot not reused");
    planner::apply(&b, &diff, "user").unwrap();
    assert_eq!(agendas::push::push(&b, &api_for).unwrap().created, 1);

    // Undoing the first planning removes its events from the calendars.
    let first: i64 = b
        .conn
        .query_row("SELECT id FROM actions WHERE kind='routine_planned' ORDER BY id LIMIT 1", [], |r| r.get(0))
        .unwrap();
    second_brain::actions::undo(&b.conn, first).unwrap();
    let rep = agendas::push::push(&b, &api_for).unwrap();
    assert!(rep.removed >= 2, "{rep:?}");
}

#[test]
fn a_session_moved_by_the_app_keeps_its_new_time_after_reading_the_calendar() {
    let d = tempfile::tempdir().unwrap();
    let b = Brain::open_with(d.path(), own_cfg(), Provider::None, monday()).unwrap();
    let me = fake();
    let api_for = |a: &str| (a == "me").then_some(&me as &dyn AgendaApi);
    tasks::add(&b, "Revise chapter 2 by Friday").unwrap();
    tasks::edit(&b, 1, None, None, Some(60), None, None).unwrap();
    planner::apply(&b, &planner::compute(&b).unwrap(), "user").unwrap();
    agendas::push::push(&b, &api_for).unwrap();
    let sid: i64 = b.conn.query_row("SELECT id FROM sessions WHERE status='planned'", [], |r| r.get(0)).unwrap();

    let start = monday() + Duration::days(2) + Duration::hours(7);
    let end = start + Duration::hours(1);
    agendas::push::move_session(&b, &api_for, sid, start, end).unwrap();
    agendas::sync(&b, &api_for).unwrap();

    let kept: String = b.conn.query_row("SELECT start FROM sessions WHERE id=?1", [sid], |r| r.get(0)).unwrap();
    assert_eq!(kept, second_brain::util::ts(start), "the calendar read did not take the old time back");
    let study = me.events("c-study", monday(), monday() + Duration::days(8)).unwrap();
    assert_eq!(study.len(), 1);
    assert_eq!((study[0].start, study[0].end), (start, end));
}

#[test]
fn a_target_calendar_must_be_editable() {
    let mut c = own_cfg();
    c.routines[0].calendar = "me/Courses".into();
    assert!(c.validate().unwrap_err().to_string().contains("edit = true"));
    let mut c = own_cfg();
    c.schedule.session_calendars.insert("Side".into(), "me/Nope".into());
    assert!(c.validate().is_err());
}

#[test]
fn blocks_already_in_second_brain_move_to_their_new_calendar() {
    let d = tempfile::tempdir().unwrap();
    // Planned and pushed to Second Brain first (no target calendars yet).
    let mut c = own_cfg();
    c.routines[0].calendar.clear();
    c.schedule.sessions_calendar.clear();
    let b = Brain::open_with(d.path(), c, Provider::None, monday()).unwrap();
    let sb = Backend::Fake(RefCell::new(FakeCal::default()));
    calendar::sync(&b, &sb, false).unwrap();
    let diff = planner::compute(&b).unwrap();
    planner::apply(&b, &diff, "user").unwrap();
    let pushed = calendar::sync(&b, &sb, true).unwrap().pushed;
    let sport = of(&diff, "Sport").len();

    // Then Sport gets its own calendar: its blocks leave Second Brain and go there.
    drop(b);
    let b = Brain::open_with(d.path(), own_cfg(), Provider::None, monday()).unwrap();
    let me = fake();
    let api_for = |a: &str| (a == "me").then_some(&me as &dyn AgendaApi);
    let rep = calendar::sync(&b, &sb, true).unwrap();
    assert_eq!(rep.removed, sport);
    if let Backend::Fake(f) = &sb {
        assert_eq!(f.borrow().events.values().filter(|e| !e.2).count(), pushed - sport);
    }
    assert_eq!(agendas::push::push(&b, &api_for).unwrap().created, sport);
    assert_eq!(me.events("c-sport", monday(), monday() + Duration::days(8)).unwrap().len(), sport);
    // Sunday: this week's block is already there, nothing reported as missing.
    let sunday = monday() + Duration::days(6);
    drop(b);
    let b = Brain::open_with(d.path(), own_cfg(), Provider::None, sunday).unwrap();
    let diff = planner::compute(&b).unwrap();
    assert!(
        diff.routine_shortfall.iter().all(|(n, w, _)| n != "Sport" || *w != monday().date_naive()),
        "{:?}",
        diff.routine_shortfall
    );
}

#[test]
fn sessions_within_the_prefix_hours_get_the_prefix() {
    let d = tempfile::tempdir().unwrap();
    let mut c = own_cfg();
    c.schedule.session_prefix = "LIB: ".into();
    c.schedule.session_prefix_hours = vec!["daily 10:00-12:00".into()];
    let b = Brain::open_with(d.path(), c, Provider::None, monday()).unwrap();
    tasks::add(&b, "Revise chapter 2 by Friday").unwrap();
    // No note syntax any more: the estimate is set as `sb task edit 1 --est 120` does.
    tasks::edit(&b, 1, None, None, Some(120), None, None).unwrap();
    let inside = Iv { start: at(8, 10, 0), end: at(8, 11, 0) };
    let across = Iv { start: at(8, 11, 30), end: at(8, 12, 30) };
    assert_eq!(planner::session_title(&b, 1, &inside), "LIB: Revise chapter 2");
    assert_eq!(planner::session_title(&b, 1, &across), "Revise chapter 2");

    // An event written before the prefix existed is renamed at the next push.
    let me = fake();
    let api_for = |a: &str| (a == "me").then_some(&me as &dyn AgendaApi);
    let diff = planner::compute(&b).unwrap();
    planner::apply(&b, &diff, "user").unwrap();
    agendas::push::push(&b, &api_for).unwrap();
    let study = me.events("c-study", monday(), monday() + Duration::days(8)).unwrap();
    let mut first = study[0].clone();
    first.title = "old title".into();
    me.put("c-study", first.clone());
    let rep = agendas::push::push(&b, &api_for).unwrap();
    assert_eq!(rep.renamed, 1);
    let now = me.event("c-study", &first.id).unwrap().unwrap();
    assert_eq!(now.title, planner::session_title(&b, 1, &Iv { start: now.start, end: now.end }));
    assert_eq!(agendas::push::push(&b, &api_for).unwrap().renamed, 0);
}

#[test]
fn sessions_can_be_all_day_events_with_their_time_in_the_title() {
    let d = tempfile::tempdir().unwrap();
    let mut c = own_cfg();
    c.schedule.sessions_all_day = true;
    let b = Brain::open_with(d.path(), c, Provider::None, monday()).unwrap();
    let me = fake();
    let api_for = |a: &str| (a == "me").then_some(&me as &dyn AgendaApi);
    tasks::add(&b, "Revise chapter 2 by Friday").unwrap();
    // No note syntax any more: the estimate is set as `sb task edit 1 --est 120` does.
    tasks::edit(&b, 1, None, None, Some(120), None, None).unwrap();
    let diff = planner::compute(&b).unwrap();
    planner::apply(&b, &diff, "user").unwrap();
    let rep = agendas::push::push(&b, &api_for).unwrap();
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    let window = (monday(), monday() + Duration::days(8));
    let study = me.events("c-study", window.0, window.1).unwrap();
    assert!(!study.is_empty());
    let sessions = planner::sessions_between(&b, window.0, window.1, &["planned"]).unwrap();
    for e in &study {
        assert!(e.all_day && !e.busy, "{e:?}");
        let title = |iv: &Iv| {
            let (h1, h2) = (iv.start.with_timezone(&b.tz), iv.end.with_timezone(&b.tz));
            format!("{}-{} · Revise chapter 2", h1.format("%H:%M"), h2.format("%H:%M"))
        };
        assert!(
            sessions.iter().any(|s| local_day(&b, &s.iv) == e.start.date_naive() && title(&s.iv) == e.title),
            "{}",
            e.title
        );
    }

    // Read back: same day, nothing moved; the plan stays as it is.
    let r = agendas::sync(&b, &api_for).unwrap();
    assert!(r.changes.is_empty(), "{r:?}");
    let moves: i64 =
        b.conn.query_row("SELECT count(*) FROM actions WHERE kind='moved_in_calendar'", [], |r| r.get(0)).unwrap();
    assert_eq!(moves, 0, "an all-day session on its own day has not moved");
    let again = planner::compute(&b).unwrap();
    assert!(again.cancel.is_empty() && again.create.is_empty(), "{again:?}");
    assert_eq!(agendas::push::push(&b, &api_for).unwrap().renamed, 0);

    // Moved to the next day in Google: the session keeps its time on that day.
    let hhmm = &study[0].title[..5];
    let before = sessions
        .iter()
        .find(|s| {
            local_day(&b, &s.iv) == study[0].start.date_naive()
                && s.iv.start.with_timezone(&b.tz).format("%H:%M").to_string() == hhmm
        })
        .unwrap()
        .clone();
    let mut moved = study[0].clone();
    moved.start += Duration::days(1);
    moved.end += Duration::days(1);
    me.put("c-study", moved);
    agendas::sync(&b, &api_for).unwrap();
    let after: String = b.conn.query_row("SELECT start FROM sessions WHERE id=?1", [before.id], |r| r.get(0)).unwrap();
    assert_eq!(after, second_brain::util::ts(before.iv.start + Duration::days(1)));
}
