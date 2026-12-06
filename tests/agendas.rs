//! Calendars of connected accounts with a fake Google API (no network).
//! All names and events are fictitious.

use chrono::{DateTime, Duration, TimeZone, Utc};
use second_brain::Brain;
use second_brain::agendas::{self, AgendaApi, Ev, FakeAgenda};
use second_brain::config::{AccountConfig, CalendarSource, Config};
use second_brain::inference::Provider;
use second_brain::{planner, tasks};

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

// ---------------------------------------------------------------------------
// Proposals: from mail or a request, applied only after acceptance, undoable.

use second_brain::agendas::propose;
use second_brain::config::MailCategory;
use second_brain::inference::Request;
use second_brain::mail::{self, gmail::FakeMail, gmail::Meta};
use std::sync::Arc;

fn edit_cfg() -> Config {
    let mut c = cfg();
    c.accounts[0].services.push("mail".into());
    c.calendars[0].edit = true; // Courses; Exams stays read only
    c
}

fn synced(d: &std::path::Path, c: Config, p: Provider) -> (Brain, FakeAgenda, FakeAgenda) {
    let brain = Brain::open_with(d, c, p, now()).unwrap();
    let (school, work) = setup();
    run(&brain, &school, &work);
    (brain, school, work)
}

fn draft(brain: &Brain, v: serde_json::Value) -> propose::Draft {
    propose::parse_draft(brain, &v).unwrap()
}

fn queue(brain: &Brain, v: serde_json::Value) -> i64 {
    let d = draft(brain, v);
    let t = propose::target(brain, &d, Some("school")).unwrap();
    propose::add(&brain.conn, "user", None, &d, &t, now()).unwrap()
}

fn start_of(api: &FakeAgenda, cal: &str, id: &str) -> Option<String> {
    api.event(cal, id).unwrap().map(|e| e.start.format("%d %H:%M").to_string())
}

#[test]
fn drafts_are_validated() {
    let d = tempfile::tempdir().unwrap();
    let brain = Brain::open_with(d.path(), edit_cfg(), Provider::None, now()).unwrap();
    let bad = |v: serde_json::Value| propose::parse_draft(&brain, &v).unwrap_err();
    assert!(bad(serde_json::json!({"op":"rename","title":"x"})).contains("op"));
    assert!(bad(serde_json::json!({"op":"create","title":"x"})).contains("start"));
    assert!(bad(serde_json::json!({"op":"create","title":"x","start":"2026-12-09"})).contains("time"));
    assert!(bad(serde_json::json!({"op":"move","title":"x","start":"2026-12-09T10:00"})).contains("old"));
    assert!(bad(serde_json::json!({"op":"cancel","title":"x","old":"2026-12-01"})).contains("past"));
    assert!(
        bad(serde_json::json!({"op":"create","title":"x","start":"2026-12-09T10:00","end":"2026-12-09T09:00"}))
            .contains("end")
    );
    // Local time (Paris), one hour by default.
    let ok =
        draft(&brain, serde_json::json!({"op":"create","title":" Team  <b>meeting</b> ","start":"2026-12-09T10:00"}));
    assert_eq!(ok.title, "Team b meeting /b");
    assert_eq!(ok.start.unwrap().format("%H:%M").to_string(), "09:00");
    assert_eq!((ok.end.unwrap() - ok.start.unwrap()).num_minutes(), 60);
}

#[test]
fn a_moved_course_is_found_applied_and_undone() {
    let d = tempfile::tempdir().unwrap();
    let (brain, school, work) = synced(d.path(), edit_cfg(), Provider::None);
    // Maths is on the 8th at 08:00 Paris (07:00 UTC), two hours.
    let id = queue(
        &brain,
        serde_json::json!({"op":"move","title":"Cours de maths","kind":"course","old":"2026-12-08T08:00","start":"2026-12-10T15:00","place":"Room B"}),
    );
    let p = propose::pending(&brain).unwrap().pop().unwrap();
    assert_eq!(p.event_id.as_deref(), Some("m1"));
    assert!(p.note.is_none());
    assert!(propose::describe(&brain, &p).starts_with("move: Cours de maths [school/Courses] 2026-12-08 08:00 -> "));
    assert_eq!(start_of(&school, "c-courses", "m1").as_deref(), Some("08 07:00"), "nothing written before accept");

    let api_for = |a: &str| match a {
        "school" => Some(&school as &dyn AgendaApi),
        "work" => Some(&work as &dyn AgendaApi),
        _ => None,
    };
    let out = propose::accept(&brain, id, &api_for).unwrap();
    assert!(out.contains("undo: sb undo"), "{out}");
    let e = school.event("c-courses", "m1").unwrap().unwrap();
    assert_eq!((e.start.format("%d %H:%M").to_string(), e.title.as_str()), ("10 14:00".into(), "Maths"));
    assert_eq!((e.end - e.start).num_hours(), 2, "duration kept");
    assert_eq!(e.location.as_deref(), Some("Room B"));
    // Our own write is not reported as a change at the next read.
    assert!(run(&brain, &school, &work).changes.is_empty());
    assert!(propose::accept(&brain, id, &api_for).is_err(), "applied once");

    let action: i64 =
        brain.conn.query_row("SELECT action_id FROM cal_proposals WHERE id=?1", [id], |r| r.get(0)).unwrap();
    assert!(propose::is_agenda_action(&brain, action).unwrap());
    propose::undo(&brain, action, &api_for).unwrap();
    assert_eq!(start_of(&school, "c-courses", "m1").as_deref(), Some("08 07:00"));
    assert!(propose::undo(&brain, action, &api_for).is_err(), "undone once");
    assert!(second_brain::actions::undo(&brain.conn, action).is_err());
}

#[test]
fn cancel_create_and_refusals() {
    let d = tempfile::tempdir().unwrap();
    let (brain, school, work) = synced(d.path(), edit_cfg(), Provider::None);
    let api_for = |a: &str| match a {
        "school" => Some(&school as &dyn AgendaApi),
        "work" => Some(&work as &dyn AgendaApi),
        _ => None,
    };
    // Cancel, then undo: the event comes back (with a new id).
    let id = queue(&brain, serde_json::json!({"op":"cancel","title":"Physics","old":"2026-12-09"}));
    propose::accept(&brain, id, &api_for).unwrap();
    assert!(school.event("c-courses", "p1").unwrap().is_none());
    let action: i64 =
        brain.conn.query_row("SELECT action_id FROM cal_proposals WHERE id=?1", [id], |r| r.get(0)).unwrap();
    propose::undo(&brain, action, &api_for).unwrap();
    let back = school.events("c-courses", now(), now() + Duration::days(7)).unwrap();
    assert!(back.iter().any(|e| e.title == "Physics" && e.start.format("%d %H").to_string() == "09 13"));

    // Create: goes to the editable calendar of that kind.
    let id = queue(
        &brain,
        serde_json::json!({"op":"create","title":"Extra lab","kind":"course","start":"2026-12-11T09:00","end":"2026-12-11T11:00"}),
    );
    propose::accept(&brain, id, &api_for).unwrap();
    assert!(
        school.events("c-courses", now(), now() + Duration::days(7)).unwrap().iter().any(|e| e.title == "Extra lab")
    );

    // No editable calendar for exams: queued with a note, refused at accept.
    let id = queue(&brain, serde_json::json!({"op":"create","title":"Oral","kind":"exam","start":"2026-12-11T14:00"}));
    let p = propose::pending(&brain).unwrap().into_iter().find(|p| p.id == id).unwrap();
    assert!(p.note.as_deref().unwrap().contains("no editable calendar"));
    assert!(propose::accept(&brain, id, &api_for).unwrap_err().to_string().contains("cannot be applied"));

    // Moving an event of a read-only calendar is refused, nothing written.
    let mut c = edit_cfg();
    c.calendars[0].edit = false;
    drop(brain);
    let brain = Brain::open_with(d.path(), c, Provider::None, now()).unwrap();
    let id = queue(
        &brain,
        serde_json::json!({"op":"move","title":"Maths","old":"2026-12-08T08:00","start":"2026-12-12T08:00"}),
    );
    let err = propose::accept(&brain, id, &api_for).unwrap_err().to_string();
    assert!(err.contains("read only"), "{err}");
    assert_eq!(start_of(&school, "c-courses", "m1").as_deref(), Some("08 07:00"));

    // No match, or two equally good ones: a note, never a guess.
    let id = queue(&brain, serde_json::json!({"op":"cancel","title":"Biology","old":"2026-12-08"}));
    let p = propose::pending(&brain).unwrap().into_iter().find(|p| p.id == id).unwrap();
    assert!(p.note.as_deref().unwrap().contains("no matching event"));
    school.put("c-courses", ev("m2", "Maths", 8, 15, 1));
    run(&brain, &school, &work);
    let id = queue(&brain, serde_json::json!({"op":"cancel","title":"Maths","old":"2026-12-08"}));
    let p = propose::pending(&brain).unwrap().into_iter().find(|p| p.id == id).unwrap();
    assert!(p.note.as_deref().unwrap().contains("several"));

    let n = propose::pending(&brain).unwrap().len();
    propose::reject(&brain, id).unwrap();
    assert_eq!(propose::pending(&brain).unwrap().len(), n - 1);
}

#[test]
fn mail_proposes_calendar_changes_only_after_acceptance() {
    let d = tempfile::tempdir().unwrap();
    let mut c = edit_cfg();
    c.mail.categories = vec![
        MailCategory { id: "school".into(), description: "courses".into(), minimal: false, suggest: true },
        MailCategory { id: "private".into(), description: "health".into(), minimal: true, suggest: true },
    ];
    let prompts = Arc::new(std::sync::Mutex::new(vec![]));
    let log = prompts.clone();
    let provider = Provider::Mock(Arc::new(move |req: &Request| {
        log.lock().unwrap().push(req.prompt.clone());
        Ok(serde_json::json!({
            "mails": [{"m":1,"cat":"school","sum":"Maths moved"},{"m":2,"cat":"private","sum":"appointment"}],
            "items": [
                {"t":"cal","b":1,"op":"move","title":"Maths","kind":"course","old":"2026-12-08T08:00","start":"2026-12-09T10:00"},
                {"t":"cal","b":2,"op":"create","title":"Doctor","start":"2026-12-09T17:00"},
                {"t":"cal","b":1,"op":"move","title":"Maths"}
            ]
        })
        .to_string())
    }));
    let (brain, school, _work) = synced(d.path(), c, provider);
    let mb = FakeMail::default();
    let meta = |id: &str, subject: &str| Meta {
        id: id.into(),
        thread_id: id.into(),
        from: "Teacher <t@school.example>".into(),
        to: "me@school.example".into(),
        subject: subject.into(),
        internal_ms: now().timestamp_millis() - 3_600_000,
        labels: vec!["INBOX".into()],
        ..Default::default()
    };
    mb.push(meta("a1", "Maths class moved"), "The Monday maths class moves to Wednesday 10:00.");
    mb.push(meta("a2", "Appointment"), "Your appointment on Wednesday 17:00.");
    mail::sync_account(&brain, "school", &mb).unwrap();
    let r = mail::process_pending(&brain, &|_| Some(&mb as &dyn mail::gmail::MailApi)).unwrap();
    assert_eq!(r.cal_proposals, 1, "{:?}", r.rejected);
    assert!(r.rejected.iter().any(|e| e.contains("private")));
    assert!(r.rejected.iter().any(|e| e.contains("new start")));
    assert!(prompts.lock().unwrap()[0].contains("<kinds>course, exam, work</kinds>"));

    let p = propose::pending(&brain).unwrap().pop().unwrap();
    assert_eq!((p.origin.as_str(), p.event_id.as_deref()), ("mail", Some("m1")));
    assert_eq!(p.mail_subject.as_deref(), Some("Maths class moved"));
    assert_eq!(start_of(&school, "c-courses", "m1").as_deref(), Some("08 07:00"), "never written by itself");
}

#[test]
fn a_request_becomes_proposals() {
    let d = tempfile::tempdir().unwrap();
    let mut c = edit_cfg();
    c.calendars.push(CalendarSource { edit: true, ..cal("work", "Side project", "startup", true) });
    c.accounts[1].services = vec!["calendar".into()];
    let seen = Arc::new(std::sync::Mutex::new(String::new()));
    let log = seen.clone();
    let provider = Provider::Mock(Arc::new(move |req: &Request| {
        *log.lock().unwrap() = req.prompt.clone();
        Ok(serde_json::json!({"items": [
            {"op":"create","title":"Projet","kind":"startup","start":"2026-12-10T18:00","end":"2026-12-10T20:00"},
            {"op":"move","title":"maths","old":"2026-12-08","start":"2026-12-09T10:00"},
            {"op":"create","title":"Bad"}
        ]})
        .to_string())
    }));
    let (brain, school, work) = synced(d.path(), c, provider);
    let (drafts, errors) =
        propose::understand(&brain, "projet jeudi 18h-20h, et maths de demain passe à mercredi 10h").unwrap();
    assert_eq!(drafts.len(), 2);
    assert_eq!(errors.len(), 1);
    let prompt = seen.lock().unwrap().clone();
    assert!(prompt.contains("\"demain\"=2026-12-08"), "{prompt}");
    assert!(prompt.contains("<kinds>course, startup</kinds>"), "only editable kinds: {prompt}");

    let ids = propose::queue_request(&brain, &drafts, None).unwrap();
    let ps: Vec<_> = ids.iter().map(|i| propose::get(&brain, *i).unwrap().unwrap()).collect();
    assert_eq!(ps[0].calendar.as_deref(), Some("Side project"));
    assert_eq!(ps[1].event_id.as_deref(), Some("m1"));
    let api_for = |a: &str| match a {
        "school" => Some(&school as &dyn AgendaApi),
        "work" => Some(&work as &dyn AgendaApi),
        _ => None,
    };
    // The work account in the fake has no "Side project" calendar: reported, nothing else touched.
    assert!(propose::accept(&brain, ids[0], &api_for).unwrap_err().to_string().contains("no calendar named"));
    propose::accept(&brain, ids[1], &api_for).unwrap();
    assert_eq!(start_of(&school, "c-courses", "m1").as_deref(), Some("09 09:00"));

    // Forced calendar, and the model inventing a time absent from the text.
    let ids = propose::queue_request(&brain, &drafts[..1], Some("school/courses")).unwrap();
    assert_eq!(propose::get(&brain, ids[0]).unwrap().unwrap().calendar.as_deref(), Some("Courses"));
    assert!(
        propose::queue_request(&brain, &drafts, Some("school/Exams")).unwrap_err().to_string().contains("read only")
    );
    let (drafts, errors) = propose::understand(&brain, "projet jeudi").unwrap();
    assert_eq!(drafts.iter().filter(|d| d.op != propose::Op::Cancel).count(), 0);
    assert!(errors.iter().any(|e| e.contains("no time")));
}

#[test]
fn exams_get_a_revision_task_that_follows_them() {
    use second_brain::agendas::revise::{self, Need};
    let d = tempfile::tempdir().unwrap();
    let mut c = cfg();
    c.language = "fr".into();
    c.schedule.exam_revision_minutes = 240;
    c.schedule.work_hours = vec!["daily 10:00-21:00".into()];
    let brain = Brain::open_with(d.path(), c.clone(), Provider::None, now()).unwrap();
    let (school, work) = setup();
    school.put("c-exams", ev("x1", "Partiel MT01", 15, 8, 2));
    run(&brain, &school, &work);

    let needs = revise::needs(&brain).unwrap();
    // The all-day "Report due" (10th) and the exam on the 15th, both in the exam calendar.
    assert_eq!(needs.len(), 2, "{needs:?}");
    let Need::Create { title, due, minutes, .. } = &needs[1] else { panic!("{needs:?}") };
    assert_eq!((title.as_str(), due.to_string().as_str(), *minutes), ("Réviser : Partiel MT01", "2026-12-14", 240));
    revise::apply(&brain, &needs).unwrap();
    assert!(revise::needs(&brain).unwrap().is_empty(), "created once");

    // The planner books it before the due date.
    let diff = planner::compute(&brain).unwrap();
    let id: i64 = brain.conn.query_row("SELECT id FROM tasks WHERE origin='exam:school/x1'", [], |r| r.get(0)).unwrap();
    let mine: Vec<_> = diff.create.iter().filter(|(t, _)| *t == id).collect();
    assert_eq!(mine.iter().map(|(_, iv)| iv.minutes()).sum::<i64>(), 240);
    assert!(mine.iter().all(|(_, iv)| iv.end <= Utc.with_ymd_and_hms(2026, 12, 14, 23, 0, 0).unwrap()));

    // The exam moves: the due date follows (undoable).
    school.put("c-exams", ev("x1", "Partiel MT01", 17, 8, 2));
    run(&brain, &school, &work);
    let needs = revise::needs(&brain).unwrap();
    assert_eq!(
        needs,
        vec![Need::Redate { task: id, title: "Réviser : Partiel MT01".into(), due: "2026-12-16".parse().unwrap() }]
    );
    revise::apply(&brain, &needs).unwrap();
    let due: String = brain.conn.query_row("SELECT due FROM tasks WHERE id=?1", [id], |r| r.get(0)).unwrap();
    assert_eq!(due, "2026-12-16");

    // A cancelled revision task is not created again.
    tasks::set_status(&brain, id, "cancelled").unwrap();
    assert!(revise::needs(&brain).unwrap().is_empty());

    // Off by default.
    c.schedule.exam_revision_minutes = 0;
    drop(brain);
    let brain = Brain::open_with(d.path(), c, Provider::None, now()).unwrap();
    assert!(revise::needs(&brain).unwrap().is_empty());
}
