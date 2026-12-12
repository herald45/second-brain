//! Checklists written with the task syntax: `- [ ] Rendre le dossier 2027-01-08 ~2h !! +Cours`
//! (box, title, date, `~` estimate, `!` priority, `+` project). The journal is plain text
//! read by the model; this syntax only stays for the files that are checklists by nature,
//! the goals of `vault/objectifs/` and their milestones, so they need no model.

use crate::dates::{self, DateMatch};
use crate::journal::strip_marker;
use crate::memory::{self, ApplyStats, Item};
use anyhow::Result;
use chrono::NaiveDate;

#[derive(Debug, Clone, PartialEq)]
pub enum CheckState {
    Open,
    Done,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TaskSpec {
    pub title: String,
    pub state: CheckState,
    pub due: Option<NaiveDate>,
    pub estimate_min: Option<i64>,
    pub priority: Option<i64>,
    /// `[[Name]]` or `+name` references; resolved to projects by the caller.
    pub refs: Vec<String>,
    /// Existing task id given as `#t12`.
    pub task_id: Option<i64>,
    /// `+name` references: explicit project declarations.
    pub new_projects: Vec<String>,
}

/// Explicitly typed lines that need no model.
#[derive(Debug, Clone, PartialEq)]
pub enum Explicit {
    Task(TaskSpec),
    Decision(String),
    Idea(String),
    Knowledge(String),
}

pub fn explicit(text: &str, today: NaiveDate) -> Option<Explicit> {
    let t = strip_marker(text).trim();
    let lower = t.to_lowercase();
    for (marker, state) in [("[ ]", CheckState::Open), ("[x]", CheckState::Done), ("[-]", CheckState::Cancelled)] {
        if lower.starts_with(marker) {
            let body = t[3..].trim();
            if body.is_empty() {
                return None;
            }
            return Some(Explicit::Task(parse_task(body, state, today)));
        }
    }
    for p in ["todo", "à faire", "a faire"] {
        if let Some(body) = after_label(t, &lower, p) {
            return Some(Explicit::Task(parse_task(body, CheckState::Open, today)));
        }
    }
    for (p, f) in [
        ("decision", Explicit::Decision as fn(String) -> Explicit),
        ("décision", Explicit::Decision),
        ("decided", Explicit::Decision),
        ("idea", Explicit::Idea),
        ("idée", Explicit::Idea),
        ("idee", Explicit::Idea),
        ("til", Explicit::Knowledge),
        ("learned", Explicit::Knowledge),
        ("appris", Explicit::Knowledge),
    ] {
        if let Some(body) = after_label(t, &lower, p).filter(|b| !b.is_empty()) {
            return Some(f(body.to_string()));
        }
    }
    None
}

/// Text after "Label:" or the French "Label :" (a space, even non-breaking,
/// before the colon). `lower` is `t` lowercased.
fn after_label<'a>(t: &'a str, lower: &str, label: &str) -> Option<&'a str> {
    let rest = lower.strip_prefix(label)?;
    let colon = rest.trim_start_matches([' ', '\u{a0}', '\u{202f}']).strip_prefix(':')?;
    // The label, spaces and colon keep their byte length when lowercased.
    t.get(lower.len() - colon.len()..).map(str::trim)
}

pub fn parse_task(body: &str, state: CheckState, today: NaiveDate) -> TaskSpec {
    let mut text = body.trim().to_string();
    if let Some(inner) = text.strip_prefix("~~").and_then(|s| s.strip_suffix("~~")) {
        text = inner.to_string();
    }
    let refs = wikilinks(&text);
    let mut spec = TaskSpec {
        title: String::new(),
        state,
        due: None,
        estimate_min: None,
        priority: None,
        refs,
        task_id: None,
        new_projects: vec![],
    };

    let mut kept = vec![];
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut idx = 0;
    while idx < words.len() {
        let w = words[idx];
        let wl = w.to_lowercase();
        let wl = wl.trim_matches(|c: char| c == '(' || c == ')' || c == ',' || c == ';');
        if let Some(id) = wl.strip_prefix("#t").and_then(|n| n.parse().ok()) {
            spec.task_id = Some(id);
        } else if let Some(p) = priority_token(wl) {
            spec.priority = Some(p);
        } else if let Some(m) = estimate_token(wl, words.get(idx + 1).map(|s| s.to_lowercase())) {
            spec.estimate_min = Some(m.0);
            idx += m.1;
        } else if let Some(p) = w.strip_prefix('+').filter(|p| p.len() > 1) {
            let name = p.replace(['-', '_'], " ");
            spec.refs.push(name.clone());
            spec.new_projects.push(name);
        } else {
            kept.push(w);
        }
        idx += 1;
    }
    let mut title = kept.join(" ");
    if let Some(m) = dates::find_dates(&title, today).into_iter().last() {
        spec.due = Some(m.date);
        title = remove_span(&title, &m);
    }
    if let Some(rest) = title.to_lowercase().find("due:").map(|p| (p, title.clone())) {
        let (p, t) = rest;
        title = format!("{}{}", &t[..p], &t[p + 4..]);
    }
    spec.title = clean_title(&title.replace("[[", "").replace("]]", ""));
    spec
}

fn remove_span(text: &str, m: &DateMatch) -> String {
    format!("{} {}", &text[..m.start], &text[m.end..])
}

fn clean_title(t: &str) -> String {
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    let t = t.trim_matches(|c: char| c.is_whitespace() || ",;:-–(".contains(c)).replace(" ,", ",");
    let mut c = t.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

fn priority_token(w: &str) -> Option<i64> {
    match w {
        "!!!" | "!1" | "p1" | "#p1" | "#urgent" => Some(1),
        "!!" | "!2" | "p2" | "#p2" | "#important" => Some(2),
        "!3" | "p3" | "#p3" => Some(3),
        "!4" | "p4" | "#p4" | "#someday" => Some(4),
        _ => None,
    }
}

/// `2h`, `90m`, `1.5h`, `~45min`, `est:2h`, `2 hours`. Returns (minutes, extra words consumed).
fn estimate_token(w: &str, next: Option<String>) -> Option<(i64, usize)> {
    let w = w.trim_start_matches("est:").trim_start_matches('~');
    let num_end = w.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(w.len());
    if num_end == 0 {
        return None;
    }
    let n: f64 = w[..num_end].parse().ok()?;
    let (unit, extra) = if num_end == w.len() {
        (next.unwrap_or_default().trim_matches(|c: char| !c.is_alphanumeric()).to_string(), 1)
    } else {
        (w[num_end..].to_string(), 0)
    };
    let mins = match unit.as_str() {
        "h" | "hr" | "hrs" | "hour" | "hours" => n * 60.0,
        "m" | "min" | "mins" | "minute" | "minutes" => n,
        _ => return None,
    };
    let mins = mins.round() as i64;
    (5..=2400).contains(&mins).then_some((mins, extra))
}

pub fn wikilinks(text: &str) -> Vec<String> {
    let mut out = vec![];
    let mut rest = text;
    while let Some(s) = rest.find("[[") {
        let after = &rest[s + 2..];
        let Some(e) = after.find("]]") else { break };
        let inner = after[..e].split('|').next().unwrap_or("").trim();
        if !inner.is_empty() && !out.iter().any(|x: &String| x == inner) {
            out.push(inner.to_string());
        }
        rest = &after[e + 2..];
    }
    out
}

/// The memory item of an explicit line (a milestone becomes a firm task).
pub fn explicit_to_item(conn: &rusqlite::Connection, e: Explicit) -> Result<Item> {
    Ok(match e {
        Explicit::Task(t) => {
            // `+name` creates/links a project explicitly; `[[Name]]` only links existing ones.
            let mut proj = None;
            for p in &t.new_projects {
                memory::ensure_entity(conn, "project", p, &mut ApplyStats::default())?;
            }
            for r in &t.refs {
                if memory::find_entity(conn, r)?.is_some_and(|(_, k)| k == "project") {
                    proj = Some(r.clone());
                    break;
                }
            }
            Item::Task {
                b: 1,
                title: t.title,
                due: t.due.map(|d| d.to_string()),
                est: t.estimate_min,
                proj,
                pri: t.priority,
                firm: true,
                done: t.state == CheckState::Done,
                cancelled: t.state == CheckState::Cancelled,
                task_ref: t.task_id,
            }
        }
        Explicit::Decision(text) => Item::Decision { b: 1, text, proj: None },
        Explicit::Idea(text) => {
            let title = crate::util::truncate_chars(&text, 50);
            Item::Idea { b: 1, title, text, proj: None, area: None, theme: None }
        }
        Explicit::Knowledge(text) => {
            // Concept = first wikilink, else the leading words.
            let concept = wikilinks(&text)
                .into_iter()
                .next()
                .unwrap_or_else(|| text.split_whitespace().take(4).collect::<Vec<_>>().join(" "));
            Item::Knowledge {
                b: 1,
                concept,
                point: text.replace("[[", "").replace("]]", ""),
                related: vec![],
                proj: vec![],
                ep: None,
                area: None,
                theme: None,
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 11, 7).unwrap()
    }

    #[test]
    fn checkbox_task() {
        let Some(Explicit::Task(t)) = explicit("- [ ] Finish prototype before Sunday ~3h !! +saas", today()) else {
            panic!()
        };
        assert_eq!(t.title, "Finish prototype");
        assert_eq!(t.due, Some(today()));
        assert_eq!(t.estimate_min, Some(180));
        assert_eq!(t.priority, Some(2));
        assert_eq!(t.refs, vec!["saas"]);
        let Some(Explicit::Task(d)) = explicit("- [x] Send invoice for [[Client Work]] #t4 (30 min)", today()) else {
            panic!()
        };
        assert_eq!(d.state, CheckState::Done);
        assert_eq!(d.task_id, Some(4));
        assert_eq!(d.estimate_min, Some(30));
        assert_eq!(d.refs, vec!["Client Work"]);
        assert_eq!(d.title, "Send invoice for Client Work");
    }

    #[test]
    fn prefixes() {
        assert_eq!(explicit("Decision: use SQLite", today()), Some(Explicit::Decision("use SQLite".into())));
        assert_eq!(explicit("plain text", today()), None);
    }

    #[test]
    fn prefixes_francais() {
        assert_eq!(explicit("Décision : passer à SQLite", today()), Some(Explicit::Decision("passer à SQLite".into())));
        assert_eq!(explicit("Idée: un club de lecture", today()), Some(Explicit::Idea("un club de lecture".into())));
        assert_eq!(explicit("IDÉE\u{a0}: ranger le bureau", today()), Some(Explicit::Idea("ranger le bureau".into())));
        assert_eq!(
            explicit("Appris : le passé composé", today()),
            Some(Explicit::Knowledge("le passé composé".into()))
        );
        assert_eq!(explicit("Idéalement je dormirais plus", today()), None);
        let Some(Explicit::Task(t)) = explicit("À faire : réviser le chapitre 3 d'ici vendredi ~1h", today()) else {
            panic!("task attendue")
        };
        assert_eq!(t.title, "Réviser le chapitre 3");
        assert_eq!(t.due, NaiveDate::from_ymd_opt(2026, 11, 13));
        assert_eq!(t.estimate_min, Some(60));
    }

    #[test]
    fn tache_francaise() {
        let Some(Explicit::Task(t)) = explicit("- [ ] Rendre le dossier jeudi prochain ~2h !! +Cours", today()) else {
            panic!("task attendue")
        };
        assert_eq!(t.title, "Rendre le dossier");
        assert_eq!(t.due, NaiveDate::from_ymd_opt(2026, 11, 12));
        assert_eq!(t.priority, Some(2));
        assert_eq!(t.new_projects, vec!["Cours".to_string()]);
    }
}
