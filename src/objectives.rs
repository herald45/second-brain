//! Goals: `vault/objectifs/*.md` become dated tasks the planner places in the agenda.
//!
//! ```markdown
//! ---
//! objectif: Certification
//! echeance: 2027-03-15 (any comment after the date)
//! projet: Languages
//! ---
//! # Free text (never sent to the model)
//!
//! ## Jalons
//! - [ ] Register for the exam 2027-01-10 ~30m
//! - [ ] Do a mock test ~2h
//! ```
//!
//! Read by rules only, with the journal's checkbox syntax. An ISO `echeance` becomes a
//! deadline; a milestone without a date takes it as due date. A vague one ("spring
//! 2027") gives no date. Milestones without a project take `projet`. A checked box
//! closes the task. Unchanged files cost nothing; the files are never written.

use crate::brain::Brain;
use crate::checklist::{self, Explicit, explicit_to_item};
use crate::db::{kv_get, kv_set};
use crate::ingest::IngestReport;
use crate::memory::{self, ApplyCtx, Item};
use crate::util::{parse_date, sha256_hex};
use anyhow::{Context, Result};
use chrono::NaiveDate;
use std::path::{Path, PathBuf};

/// Origin of the tasks made from goals.
pub const ORIGIN: &str = "objective";

/// Folder of the goals, in the vault.
pub const DIR: &str = "objectifs";

#[derive(Debug, Default, PartialEq)]
pub struct Goal {
    pub name: String,
    /// The `echeance` field, when it starts with an ISO date.
    pub due: Option<NaiveDate>,
    pub project: Option<String>,
    /// Milestone lines ("- [ ] …"), as written.
    pub milestones: Vec<String>,
}

/// Header fields (`key: value` between `---` lines) and the milestones of a goal file.
pub fn parse(content: &str, fallback_name: &str) -> Goal {
    let mut g = Goal { name: fallback_name.to_string(), ..Default::default() };
    let mut lines = content.lines().peekable();
    if lines.peek().is_some_and(|l| l.trim() == "---") {
        lines.next();
        for l in lines.by_ref() {
            if l.trim() == "---" {
                break;
            }
            let Some((k, v)) = l.split_once(':') else { continue };
            let v = v.trim();
            match k.trim().to_lowercase().as_str() {
                "objectif" | "goal" if !v.is_empty() => g.name = v.to_string(),
                "echeance" | "échéance" | "echéance" | "due" => {
                    g.due = v.split(|c: char| c.is_whitespace() || c == '(').next().and_then(parse_date)
                }
                "projet" | "project" if !v.is_empty() => g.project = Some(v.to_string()),
                _ => {}
            }
        }
    }
    let mut in_milestones = false;
    for l in lines {
        let t = l.trim();
        if let Some(h) = t.strip_prefix('#') {
            let h = crate::util::normalize(h.trim_start_matches('#'));
            in_milestones = h.starts_with("jalon") || h.starts_with("milestone");
            continue;
        }
        if in_milestones && t.starts_with("- [") {
            g.milestones.push(t.to_string());
        }
    }
    g
}

pub fn files(brain: &Brain) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(brain.vault().join(DIR))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "md"))
        .filter(|p| !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')))
        .collect();
    out.sort();
    out
}

/// Read every changed goal file into tasks (no model call).
pub fn sync_all(brain: &Brain, rep: &mut IngestReport) -> Result<()> {
    for f in files(brain) {
        if let Err(e) = sync_file(brain, &f, rep) {
            rep.warnings.push(format!("{}: {e:#}", f.display()));
        }
    }
    Ok(())
}

fn sync_file(brain: &Brain, path: &Path, rep: &mut IngestReport) -> Result<()> {
    let content = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("objectif");
    let key = format!("objective_hash:{stem}");
    let hash = sha256_hex(&content);
    if kv_get(&brain.conn, &key)?.as_deref() == Some(hash.as_str()) {
        return Ok(());
    }
    rep.files_changed += 1;
    let goal = parse(&content, stem);
    let today = brain.today();
    let fr = brain.cfg.language.to_lowercase().starts_with("fr");
    let tx = brain.conn.unchecked_transaction()?;
    let mut items = vec![];
    if let Some(project) = &goal.project {
        memory::ensure_entity(&tx, "project", project, &mut memory::ApplyStats::default())?;
    }
    if let Some(due) = goal.due {
        let title = format!("{} {}", if fr { "Objectif :" } else { "Goal:" }, goal.name);
        items.push(Item::Deadline { b: 1, title, date: due.to_string(), proj: goal.project.clone() });
    }
    for m in &goal.milestones {
        let Some(e @ Explicit::Task(_)) = checklist::explicit(m, today) else { continue };
        let mut item = explicit_to_item(&tx, e)?;
        if let Item::Task { due, proj, .. } = &mut item {
            if due.is_none() {
                *due = goal.due.map(|d| d.to_string());
            }
            if proj.is_none() {
                proj.clone_from(&goal.project);
            }
        }
        items.push(item);
    }
    for item in items {
        // A past date in a goal file is kept as written (the task shows as late).
        match memory::validate(item, 1, today) {
            Ok(item) => {
                let s = memory::apply(&tx, &[item], &ApplyCtx { block_ids: &[0], entry_date: today, origin: ORIGIN })?;
                rep.stats.add(&s);
            }
            Err(e) => rep.rejected.push(format!("{DIR}/{stem}.md: {e}")),
        }
    }
    kv_set(&tx, &key, &hash)?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_and_milestones() {
        let g = parse(
            "---\nobjectif: Certif\nfoo: x\necheance: 2027-03-15 (à confirmer)\nprojet: Langues\n---\n# Certif\n\
             - [ ] not a milestone\n\n## Jalons\n\n- [ ] S'inscrire 2027-01-10\n- [x] Choisir la date\n\n## Notes\n- [ ] ignored\n",
            "certif",
        );
        assert_eq!(g.name, "Certif");
        assert_eq!(g.due, NaiveDate::from_ymd_opt(2027, 3, 15));
        assert_eq!(g.project.as_deref(), Some("Langues"));
        assert_eq!(g.milestones, ["- [ ] S'inscrire 2027-01-10", "- [x] Choisir la date"]);
        let vague = parse("---\necheance: mars-avril 2027\n---\n", "x");
        assert_eq!((vague.name.as_str(), vague.due), ("x", None));
    }
}
