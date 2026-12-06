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
