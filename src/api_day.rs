//! Web views of the routines and goals, read only: `GET /v1/today` (what `sb hello`
//! shows, without syncing and without the model), `GET /v1/evening` (what `sb bye` asks,
//! answered one item at a time through jobs), `GET /v1/objectives` (goal files and the
//! state of their milestone tasks). Mail is never listed: only alerts, actions and counts.

use crate::Brain;
use crate::checklist::{CheckState, Explicit};
use crate::daily::{self, AgendaEntry};
use crate::util::{normalize, sha256_hex, truncate_chars};
use anyhow::Result;
use chrono::{DateTime, NaiveDate, Utc};
use rusqlite::OptionalExtension;
use serde_json::{Value, json};

fn hm(brain: &Brain, d: Option<DateTime<Utc>>) -> Option<String> {
    d.map(|d| brain.local(d).format("%H:%M").to_string())
}

fn entry(brain: &Brain, e: &AgendaEntry) -> Value {
    json!({
        "start": hm(brain, e.start), "end": hm(brain, e.end), "title": e.title,
        "place": e.place, "kind": e.kind, "status": e.status,
    })
}

fn task_row(brain: &Brain, x: &crate::tasks::TaskRow, today: NaiveDate) -> Value {
    json!({
        "id": x.id, "title": x.title, "kind": x.kind, "project": x.project,
        "due": x.due.map(|d| d.to_string()),
        "due_label": x.due.map(|d| crate::evening::day_label(brain, d)),
        "rel": x.due.map(|d| daily::due_rel(d, today)),
        "late": x.due.is_some_and(|d| d < today),
        "version": crate::api_workspace::task_version(brain, x.id).unwrap_or_default(),
    })
}

/// GET /v1/today
pub fn today(brain: &Brain) -> Result<Value> {
    let fr = brain.cfg.language.to_lowercase().starts_with("fr");
    let today = brain.today();
    let important: Vec<Value> = daily::important(brain, today)?
        .iter()
        .map(|i| {
            json!({
                "kind": i.kind.label(fr), "start": hm(brain, i.start), "end": hm(brain, i.end),
                "title": truncate_chars(&i.title, 120), "place": i.place, "task": i.task, "notes": i.notes,
            })
        })
        .collect();
    let agenda: Vec<Value> = daily::agenda_entries(brain, today)?.iter().map(|e| entry(brain, e)).collect();
    let late = crate::tasks::overdue(brain)?;
    let soon: Vec<_> =
        crate::tasks::deadlines(brain, 7)?.into_iter().filter(|x| x.due.is_some_and(|d| d >= today)).collect();
    let deadlines: Vec<Value> = late.iter().chain(soon.iter()).map(|x| task_row(brain, x, today)).collect();
    // The model note of this morning's `sb hello`, if any (the web never calls the model).
    let note = crate::db::kv_get(&brain.conn, daily::HELLO_NOTE)?
        .and_then(|v| serde_json::from_str::<Value>(&v).ok())
        .filter(|v| v["date"].as_str() == Some(today.to_string().as_str()))
        .and_then(|v| v["text"].as_str().map(str::to_string));
    Ok(json!({
        "date": today.to_string(),
        "label": crate::evening::day_label(brain, today),
        "important": important,
        "note": note,
        "agenda": agenda,
        "deadlines": deadlines,
        "mail": daily::mail_summary(brain, today)?,
        "messages": crate::compose::open(brain, 2)?,
    }))
}

/// One change of the evening plan the user may pick: a stable key, a group and a French line.
pub struct PlanItem {
    pub key: String,
    pub group: &'static str,
    pub text: String,
}

/// The evening plan as separate items (revision tasks, work sessions, routine blocks,
/// cancellations), plus information lines (missed sessions, time not found). Past
/// facts (missed sessions, routine blocks done) are not choices: they are recorded with
/// any application.
pub struct Plan {
    pub needs: Vec<crate::agendas::revise::Need>,
    pub diff: crate::planner::PlanDiff,
    pub items: Vec<PlanItem>,
    pub info: Vec<String>,
}

fn when(brain: &Brain, iv: &crate::planner::Iv) -> String {
    let (s, e) = (brain.local(iv.start), brain.local(iv.end));
    format!("{} {}-{}", crate::evening::day_label(brain, s.date_naive()), s.format("%H:%M"), e.format("%H:%M"))
}

fn need_key(n: &crate::agendas::revise::Need) -> String {
    format!("need:{}", &sha256_hex(&n.describe())[..16])
}

pub fn plan(brain: &Brain) -> Result<Plan> {
    use crate::agendas::revise::Need;
    let needs = crate::agendas::revise::needs(brain)?;
    let diff = crate::planner::compute(brain)?;
    let mut items = vec![];
    for n in &needs {
        let text = match n {
            Need::Create { title, due, minutes, .. } => format!(
                "{title} (échéance {}, {})",
                crate::evening::day_label(brain, *due),
                crate::tasks::fmt_min(*minutes)
            ),
            Need::Redate { task, title, due } => {
                format!(
                    "#{task} {title} : échéance déplacée au {} (examen déplacé)",
                    crate::evening::day_label(brain, *due)
                )
            }
        };
        items.push(PlanItem { key: need_key(n), group: "revision", text });
    }
    for (tid, iv) in &diff.create {
        items.push(PlanItem {
            key: format!("create:{tid}@{}", iv.start.timestamp()),
            group: "session",
            text: format!("{} : {}", when(brain, iv), crate::planner::task_title(brain, *tid)),
        });
    }
    for (name, iv) in &diff.routine_create {
        items.push(PlanItem {
            key: format!("routine:{name}@{}", iv.start.timestamp()),
            group: "routine",
            text: format!("{} : {name}", when(brain, iv)),
        });
    }
    for (id, why) in &diff.cancel {
        items.push(PlanItem {
            key: format!("cancel:{id}"),
            group: "cancel",
            text: format!("Retirer la session #{id} ({why})"),
        });
    }
    for (id, why) in &diff.routine_cancel {
        items.push(PlanItem {
            key: format!("rcancel:{id}"),
            group: "cancel",
            text: format!("Retirer le bloc de routine #{id} ({why})"),
        });
    }
    let mut info = vec![];
    if !diff.missed.is_empty() {
        info.push(format!("{} session(s) passée(s) non faite(s) : le travail sera replacé.", diff.missed.len()));
    }
    for (name, d, n) in &diff.routine_shortfall {
        info.push(format!("{name} : {n} bloc(s) sans créneau libre autour du {}.", d.format("%d/%m")));
    }
    for (tid, m) in &diff.shortfall {
        info.push(format!(
            "#{tid} {} : {m} min non placées avant l'échéance.",
            crate::planner::task_title(brain, *tid)
        ));
    }
    Ok(Plan { needs, diff, items, info })
}

/// Apply only the chosen items of the plan. Every key must still be in the plan
/// recomputed now: otherwise nothing is written (the plan changed since it was shown).
/// Returns (revision tasks written, plan changes written).
pub fn apply_plan(brain: &Brain, keys: &[String]) -> Result<(usize, usize)> {
    let p = plan(brain)?;
    let known: std::collections::HashSet<&str> = p.items.iter().map(|i| i.key.as_str()).collect();
    if let Some(k) = keys.iter().find(|k| !known.contains(k.as_str())) {
        anyhow::bail!("Le plan a changé depuis l'affichage ({k}). Recharge puis choisis de nouveau.");
    }
    let picked = |k: &str| keys.iter().any(|x| x == k);
    let needs: Vec<_> = p.needs.iter().filter(|n| picked(&need_key(n))).cloned().collect();
    let revised = if needs.is_empty() { 0 } else { crate::agendas::revise::apply(brain, &needs)? };
    let d = p.diff;
    let diff = crate::planner::PlanDiff {
        create: d
            .create
            .into_iter()
            .filter(|(t, iv)| picked(&format!("create:{t}@{}", iv.start.timestamp())))
            .collect(),
        cancel: d.cancel.into_iter().filter(|(id, _)| picked(&format!("cancel:{id}"))).collect(),
        routine_create: d
            .routine_create
            .into_iter()
            .filter(|(n, iv)| picked(&format!("routine:{n}@{}", iv.start.timestamp())))
            .collect(),
        routine_cancel: d.routine_cancel.into_iter().filter(|(id, _)| picked(&format!("rcancel:{id}"))).collect(),
        // Facts about the past, recorded with any application.
        missed: d.missed,
        routine_done: d.routine_done,
        ..Default::default()
    };
    let changes = diff.create.len() + diff.cancel.len() + diff.routine_create.len() + diff.routine_cancel.len();
    if !diff.is_empty() {
        crate::planner::apply(brain, &diff, "user")?;
    }
    Ok((revised, changes))
}

/// GET /v1/evening
pub fn evening(brain: &Brain) -> Result<Value> {
    let today = brain.today();
    let p = plan(brain)?;
    let items: Vec<Value> = p.items.iter().map(|i| json!({"key": i.key, "group": i.group, "text": i.text})).collect();
    let proposals: Vec<Value> = crate::agendas::propose::pending(brain)?
        .iter()
        .map(|p| json!({"id": p.id, "origin": p.origin, "text": crate::agendas::propose::describe(brain, p)}))
        .collect();
    let suggestions: Vec<Value> = crate::mail::suggestions(brain)?
        .into_iter()
        .map(|s| {
            let (kind, title, date) = match &s.item {
                crate::memory::Item::Task { title, due, .. } => ("task", title.clone(), due.clone()),
                crate::memory::Item::Deadline { title, date, .. } => ("event", title.clone(), Some(date.clone())),
                _ => ("other", s.describe(), None),
            };
            json!({"id": s.id, "kind": kind, "title": title, "date": date,
                   "mail_subject": truncate_chars(&s.mail_subject, 80)})
        })
        .collect();
    let proposed: Vec<Value> = crate::tasks::open_tasks(brain)?
        .into_iter()
        .filter(|x| x.status == "proposed")
        .map(|x| task_row(brain, &x, today))
        .collect();
    let none = |_: &str| -> Option<&dyn crate::mail::gmail::MailApi> { None };
    let (drafts, _) = crate::mail::drafts::of_day(brain, today, &none)?;
    let drafts: Vec<Value> =
        drafts.iter().map(|d| json!({"account": d.account, "subject": d.subject, "by_app": d.by_app})).collect();
    // LinkedIn replies: LinkedIn has no draft API, so they are copied from here.
    let linkedin: Vec<Value> = crate::linkedin::network::ready(brain)?
        .into_iter()
        .map(|d| {
            json!({"kind": d.kind.as_str(), "id": d.id, "peer": d.peer, "company": d.company, "body": d.body,
                   "link": d.link, "reason": d.reason.as_ref().map(|r| r.reason.clone()),
                   "detail": d.reason.as_ref().map(|r| r.detail.clone())})
        })
        .collect();
    // The synthesis written by tonight's `sb bye`, if it ran.
    let recap = std::fs::read_to_string(crate::evening::path(brain, today)).ok();
    let synthesis = recap.as_deref().and_then(|r| {
        r.split("\n## ")
            .find(|s| s.starts_with("Synthèse") || s.starts_with("Synthesis"))
            .and_then(|s| s.split_once('\n'))
            .map(|(_, body)| body.trim().to_string())
            .filter(|b| !b.is_empty())
    });
    let streak = crate::actions::proposal_streak(brain)?;
    Ok(json!({
        "date": today.to_string(),
        "label": crate::evening::day_label(brain, today),
        "plan": {"items": items, "info": p.info},
        "proposals": proposals,
        "suggestions": suggestions,
        "proposed": proposed,
        "drafts": drafts,
        "messages": crate::compose::open(brain, 2)?,
        "linkedin": linkedin,
        "recap": recap.is_some(),
        "synthesis": synthesis,
        "auto": {
            "streak": streak,
            "after": daily::AUTO_AFTER_DAYS,
            "mode": brain.cfg.autonomy.calendar_writes,
        },
        "pad_waiting": crate::pad::read(brain)?["unprocessed_chars"],
    }))
}

/// GET /v1/objectives: each goal file, its due date and its milestones with the state of
/// the task made from each (found by title among the tasks of origin "objective").
pub fn objectives(brain: &Brain) -> Result<Value> {
    let today = brain.today();
    let mut goals = vec![];
    for f in crate::objectives::files(brain) {
        let Ok(content) = std::fs::read_to_string(&f) else { continue };
        let stem = f.file_stem().and_then(|s| s.to_str()).unwrap_or("objectif").to_string();
        let g = crate::objectives::parse(&content, &stem);
        // The raw `echeance` line, for vague dates ("mars-avril 2027").
        let written = content
            .lines()
            .take_while(|l| !l.starts_with("# "))
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                matches!(k.trim().to_lowercase().as_str(), "echeance" | "échéance" | "echéance" | "due")
                    .then(|| v.trim().to_string())
            })
            .filter(|v| !v.is_empty());
        let mut milestones = vec![];
        let (mut done, mut total) = (0, 0);
        for m in &g.milestones {
            let Some(Explicit::Task(t)) = crate::checklist::explicit(m, today) else { continue };
            let task: Option<(i64, String, Option<String>)> = brain
                .conn
                .query_row(
                    "SELECT id, status, due FROM tasks WHERE norm=?1 AND origin=?2 ORDER BY id DESC LIMIT 1",
                    rusqlite::params![normalize(&t.title), crate::objectives::ORIGIN],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let status = match (&task, t.state) {
                (Some((_, s, _)), _) => s.clone(),
                (None, CheckState::Done) => "done".into(),
                (None, CheckState::Cancelled) => "cancelled".into(),
                (None, _) => "open".into(),
            };
            let due = task.as_ref().and_then(|x| x.2.as_deref().and_then(crate::util::parse_date)).or(t.due).or(g.due);
            total += 1;
            if status == "done" {
                done += 1;
            }
            milestones.push(json!({
                "title": t.title, "status": status, "task": task.as_ref().map(|x| x.0),
                "version": task.as_ref().and_then(|x| crate::api_workspace::task_version(brain, x.0).ok()),
                "due": due.map(|d| d.to_string()),
                "due_label": due.map(|d| crate::evening::day_label(brain, d)),
                "rel": due.filter(|_| status != "done").map(|d| daily::due_rel(d, today)),
                "late": status != "done" && status != "cancelled" && due.is_some_and(|d| d < today),
            }));
        }
        goals.push(json!({
            "file": format!("{}/{stem}.md", crate::objectives::DIR),
            "name": g.name, "project": g.project,
            "due": g.due.map(|d| d.to_string()),
            "due_label": g.due.map(|d| crate::evening::day_label(brain, d)),
            "rel": g.due.map(|d| daily::due_rel(d, today)),
            "written_due": written,
            "done": done, "total": total, "milestones": milestones,
        }));
    }
    // Nearest due date first, undated goals last.
    goals.sort_by_key(|g| (g["due"].is_null(), g["due"].as_str().unwrap_or("").to_string()));
    Ok(json!({"goals": goals}))
}

/// Push the vault after the bloc-notes was sorted: runs the vault's own
/// `scripts/sync.sh` when it has one (pull, commit, push), else nothing.
pub fn push_vault(brain: &Brain) -> Result<Option<String>> {
    let script = brain.vault().join("scripts/sync.sh");
    if !script.is_file() {
        return Ok(None);
    }
    let out = std::process::Command::new("/bin/sh").arg(&script).current_dir(brain.vault()).output()?;
    if out.status.success() {
        Ok(Some("vault synchronisé".into()))
    } else {
        // Only the last line: git messages never carry note content.
        let err = String::from_utf8_lossy(&out.stderr);
        let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("échec");
        anyhow::bail!("synchronisation du vault : {}", truncate_chars(last, 200))
    }
}
