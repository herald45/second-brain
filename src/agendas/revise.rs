//! Revision before exams: each event of a calendar with `kind = "exam"` in the
//! next `schedule.exam_revision_days` gets a task "Revise: <exam>" due the day
//! before, estimated at `schedule.exam_revision_minutes`. The planner then
//! books its work sessions like any dated task.
//!
//! One task per exam event (its origin is `exam:<account>/<event id>`): a task
//! you cancel or finish is never created again. When the exam moves, the due
//! date of the open task follows.

use crate::actions::{self, Undo};
use crate::brain::Brain;
use crate::util::{normalize, parse_ts, ts};
use anyhow::Result;
use chrono::{Duration, NaiveDate};
use rusqlite::{OptionalExtension, params};

#[derive(Debug, Clone, PartialEq)]
pub enum Need {
    /// A revision task to create.
    Create { origin: String, title: String, due: NaiveDate, minutes: i64 },
    /// The exam moved: the open task's due date follows.
    Redate { task: i64, title: String, due: NaiveDate },
}

impl Need {
    pub fn describe(&self) -> String {
        match self {
            Need::Create { title, due, minutes, .. } => {
                format!("task: {title} (due {due}, {})", crate::tasks::fmt_min(*minutes))
            }
            Need::Redate { task, title, due } => format!("task #{task} {title}: due date moves to {due} (exam moved)"),
        }
    }
}

fn prefix(brain: &Brain) -> &'static str {
    if brain.cfg.language == "fr" { "Réviser : " } else { "Revise: " }
}

/// What the exams of the next days require (nothing is written).
pub fn needs(brain: &Brain) -> Result<Vec<Need>> {
    let s = &brain.cfg.schedule;
    if s.exam_revision_minutes <= 0 {
        return Ok(vec![]);
    }
    let today = brain.today();
    let from = brain.day_start(today + Duration::days(1));
    let to = brain.day_start(today + Duration::days(s.exam_revision_days + 1));
    let mut st = brain.conn.prepare(
        "SELECT account, event_id, title, start FROM cal_events WHERE kind = 'exam' AND start >= ?1 AND start < ?2
         ORDER BY start",
    )?;
    let exams: Vec<(String, String, String, String)> = st
        .query_map([ts(from), ts(to)], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut out = vec![];
    for (account, event, title, start) in exams {
        let origin = format!("exam:{account}/{event}");
        let due = (brain.local(parse_ts(&start)?).date_naive() - Duration::days(1)).max(today);
        let known: Option<(i64, String, Option<String>, String)> = brain
            .conn
            .query_row(
                "SELECT id, status, due, title FROM tasks WHERE origin = ?1 ORDER BY id DESC LIMIT 1",
                [&origin],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        match known {
            None => out.push(Need::Create {
                origin,
                title: format!("{}{}", prefix(brain), crate::util::truncate_chars(&title, 100)),
                due,
                minutes: s.exam_revision_minutes,
            }),
            Some((task, status, old_due, title))
                if status == "open" && old_due.as_deref() != Some(&due.to_string()) =>
            {
                out.push(Need::Redate { task, title, due })
            }
            Some(_) => {}
        }
    }
    Ok(out)
}

/// Write the needs: create the tasks, move the due dates. Each change is logged and undoable.
pub fn apply(brain: &Brain, needs: &[Need]) -> Result<usize> {
    let now = ts(brain.now());
    let tx = brain.conn.unchecked_transaction()?;
    for n in needs {
        match n {
            Need::Create { origin, title, due, minutes } => {
                tx.execute(
                    "INSERT INTO tasks(kind, title, norm, status, priority, due, estimate_min, estimate_source, origin,
                        created_at, updated_at) VALUES ('task', ?1, ?2, 'open', 2, ?3, ?4, 'user', ?5, ?6, ?6)",
                    params![title, normalize(title), due.to_string(), minutes, origin, now],
                )?;
                let id = tx.last_insert_rowid();
                crate::db::fts_upsert(&tx, crate::db::DocKind::Task, id, title, "task")?;
                actions::log(
                    &tx,
                    "system",
                    "task_created",
                    &format!("#{id} {title} (due {due}) [exam revision]"),
                    Some(Undo::CancelTask { id }),
                )?;
            }
            Need::Redate { task, title, due } => {
                let snapshot = actions::TaskSnapshot::load(&tx, *task)?;
                tx.execute("UPDATE tasks SET due=?2, updated_at=?3 WHERE id=?1", params![task, due.to_string(), now])?;
                actions::log(
                    &tx,
                    "system",
                    "task_updated",
                    &format!("#{task} {title}: due {due} (exam moved)"),
                    Some(Undo::RestoreTask { snapshot }),
                )?;
            }
        }
    }
    tx.commit()?;
    Ok(needs.len())
}
