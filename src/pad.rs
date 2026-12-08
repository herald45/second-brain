//! Bloc-notes: one big Markdown file, `vault/inbox/bloc-notes.md`, written from the web app.
//!
//! Online the app reads it (content + revision), appends to it, or replaces it whole; a
//! replacement made from an old revision is refused (HTTP 409), never merged. Offline the app
//! only appends: each addition carries its own id, so one sent twice is written once.
//!
//! The evening pass reads only the text below the last dated separator line, so nothing new
//! means nothing to do and no model call. Prefixes are read by code: `#theme` (context for the
//! lines that follow, or for the rest of its line), `- [ ]` task, `!` idea, `?` question,
//! `#système` (the system's own backlog, a separate file). The remaining free text becomes one
//! journal file that the usual pipeline reads, framed `<note>…</note>` for the model and
//! checked against the same whitelist. A new dated separator then marks the text as processed.

use crate::Brain;
use crate::memory::{self, ApplyCtx, Item};
use crate::util::{norm_name, sha256_hex};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

/// The pad, relative to the vault.
pub const PAD: &str = "inbox/bloc-notes.md";
/// Where `#système` lines go.
pub const BACKLOG: &str = "inbox/systeme.md";
/// Journal files made from the pad's free text contain this in their name.
pub const NOTE_MARK: &str = "-bloc-notes-";
const SEP_START: &str = "--- traité le ";
const SEP_END: &str = " ---";
const MAX_PAD: usize = 1_048_576;
const MAX_APPEND: usize = 65_536;

/// A replacement made from a revision that is no longer the current one.
#[derive(Debug)]
pub struct Conflict {
    pub revision: String,
}
impl std::fmt::Display for Conflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Le bloc-notes a changé entre-temps (révision {}). Recharge-le avant d'enregistrer.", self.revision)
    }
}
impl std::error::Error for Conflict {}

pub fn revision(content: &str) -> String {
    sha256_hex(content)[..16].to_string()
}

fn path(brain: &Brain) -> std::path::PathBuf {
    brain.vault().join(PAD)
}

fn load(brain: &Brain) -> Result<String> {
    match std::fs::read_to_string(path(brain)) {
        Ok(s) => Ok(s),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e).context("reading the bloc-notes"),
    }
}

fn schema(brain: &Brain) -> Result<()> {
    brain.conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS pad_appends(id TEXT PRIMARY KEY, at TEXT NOT NULL, revision TEXT NOT NULL);",
    )?;
    Ok(())
}

fn is_separator(line: &str) -> bool {
    let l = line.trim();
    l.starts_with(SEP_START) && l.ends_with(SEP_END)
}

/// Byte offset where the unprocessed text starts: just after the last separator line.
pub fn processed_end(content: &str) -> usize {
    let mut end = 0;
    let mut at = 0;
    for line in content.split_inclusive('\n') {
        at += line.len();
        if is_separator(line) {
            end = at;
        }
    }
    end
}

/// GET /v1/pad
pub fn read(brain: &Brain) -> Result<Value> {
    let content = load(brain)?;
    let new = content[processed_end(&content)..].trim().chars().count();
    Ok(json!({"path": PAD, "content": content, "revision": revision(&content), "unprocessed_chars": new}))
}

/// POST /v1/pad/append: add text at the end. Returns the new revision and whether it was new.
pub fn append(brain: &Brain, id: &str, text: &str) -> Result<(String, bool)> {
    ensure!((8..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'), "invalid id");
    let text = text.trim_end();
    ensure!(!text.trim().is_empty(), "empty text");
    ensure!(text.len() <= MAX_APPEND, "text too long (64 KB at most per addition)");
    let _lock = crate::server::pad_lock(&brain.home)?;
    schema(brain)?;
    let seen: Option<String> =
        brain.conn.query_row("SELECT revision FROM pad_appends WHERE id=?1", [id], |r| r.get(0)).optional()?;
    if seen.is_some() {
        return Ok((revision(&load(brain)?), false));
    }
    let mut content = load(brain)?;
    ensure!(content.len() + text.len() < MAX_PAD, "bloc-notes full (1 MB): archive part of it first");
    if !content.is_empty() && !content.ends_with('\n') {
        content.push('\n');
    }
    content.push_str(text);
    content.push('\n');
    crate::util::atomic_write(&path(brain), &content)?;
    let rev = revision(&content);
    brain.conn.execute(
        "INSERT INTO pad_appends(id, at, revision) VALUES (?1, ?2, ?3)",
        params![id, crate::util::ts(brain.now()), rev],
    )?;
    crate::actions::log(
        &brain.conn,
        "user",
        "pad_append",
        &format!("bloc-notes: {} character(s) added", text.chars().count()),
        None,
    )?;
    Ok((rev, true))
}

/// PUT /v1/pad: replace the whole text, only from the current revision.
pub fn replace(brain: &Brain, base: &str, content: &str) -> Result<String> {
    ensure!(content.len() <= MAX_PAD, "bloc-notes too large (1 MB at most)");
    let _lock = crate::server::pad_lock(&brain.home)?;
    let current = load(brain)?;
    let rev = revision(&current);
    if rev != base {
        return Err(Conflict { revision: rev }.into());
    }
    let mut content = content.replace("\r\n", "\n");
    if !content.is_empty() && !content.ends_with('\n') {
        content.push('\n');
    }
    crate::util::atomic_write(&path(brain), &content)?;
    crate::actions::log(&brain.conn, "user", "pad_replace", "bloc-notes edited from the web app", None)?;
    Ok(revision(&content))
}

/// One line of new text, as read by code.
#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    Task { text: String, theme: Option<String> },
    Idea { text: String, theme: Option<String> },
    Question { text: String, theme: Option<String> },
    System(String),
    Free { text: String, theme: Option<String> },
}

/// `#name rest` → (name, rest). A Markdown heading ("# Title") is not a tag.
fn tag(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix('#')?;
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let name = rest[..end].trim_end_matches([':', ',', '.']);
    (!name.is_empty() && !name.starts_with('#')).then(|| (name, rest[end..].trim()))
}

fn is_system(name: &str) -> bool {
    matches!(norm_name(name).as_str(), "systeme" | "système" | "system")
}

/// Classify the new text. A `#theme` line alone sets the theme of the lines below it, until
/// a blank line or another tag; `#theme text` applies to that line only.
pub fn parse(text: &str) -> Vec<Line> {
    let mut out = vec![];
    let mut context: Option<String> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            context = None;
            continue;
        }
        if is_separator(line) {
            continue;
        }
        let (theme, body) = match tag(line) {
            Some((name, rest)) if is_system(name) => {
                if !rest.is_empty() {
                    out.push(Line::System(rest.to_string()));
                }
                continue;
            }
            Some((name, "")) => {
                context = Some(name.to_string());
                continue;
            }
            Some((name, rest)) => (Some(name.to_string()), rest),
            None => (context.clone(), line),
        };
        let item = if let Some(t) = body.strip_prefix("- [ ]").or_else(|| body.strip_prefix("[ ]")) {
            Line::Task { text: t.trim().to_string(), theme }
        } else if let Some(t) = body.strip_prefix('!') {
            Line::Idea { text: t.trim().to_string(), theme }
        } else if let Some(t) = body.strip_prefix('?') {
            Line::Question { text: t.trim().to_string(), theme }
        } else {
            Line::Free { text: body.to_string(), theme }
        };
        let empty = matches!(&item, Line::Task { text, .. } | Line::Idea { text, .. } | Line::Question { text, .. } if text.is_empty());
        if !empty {
            out.push(item);
        }
    }
    out
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct PassReport {
    pub tasks: usize,
    pub ideas: usize,
    pub questions: usize,
    pub backlog: usize,
    pub free_lines: usize,
    /// Journal file holding the free text, for the usual pipeline.
    pub note: Option<String>,
    pub warnings: Vec<String>,
}

impl PassReport {
    pub fn is_empty(&self) -> bool {
        *self == PassReport::default()
    }
    pub fn summary(&self) -> String {
        format!(
            "Bloc-notes: {} tâche(s), {} idée(s), {} question(s), {} pour le système, {} ligne(s) de texte libre",
            self.tasks, self.ideas, self.questions, self.backlog, self.free_lines
        )
    }
}

/// A theme already known (area, theme, project, goal): never created from the pad.
fn known_theme(brain: &Brain, name: &Option<String>) -> Result<Option<(String, String)>> {
    let Some(n) = name else { return Ok(None) };
    Ok(memory::find_entity(&brain.conn, n)?.and_then(|(id, kind)| {
        let name: String = brain.conn.query_row("SELECT name FROM entities WHERE id=?1", [id], |r| r.get(0)).ok()?;
        matches!(kind.as_str(), "area" | "theme" | "project" | "goal").then_some((name, kind))
    }))
}

fn idea(brain: &Brain, title: String, text: &str, theme: &Option<String>) -> Result<()> {
    let known = known_theme(brain, theme)?;
    let (proj, theme) = match known {
        Some((n, k)) if k == "project" || k == "goal" => (Some(n), None),
        Some((n, _)) => (None, Some(n)),
        None => (None, None),
    };
    let item = Item::Idea { b: 1, title, text: text.to_string(), proj, area: None, theme };
    let item = memory::validate(item, 1, brain.today()).map_err(|e| anyhow::anyhow!(e))?;
    let tx = brain.conn.unchecked_transaction()?;
    memory::apply(&tx, &[item], &ApplyCtx { block_ids: &[0], entry_date: brain.today(), origin: "user" })?;
    tx.commit()?;
    Ok(())
}

fn short_title(text: &str) -> String {
    crate::util::truncate_chars(text.split(['.', '\n']).next().unwrap_or(text).trim(), 70)
}

/// The evening pass over the bloc-notes (see the module doc). Holds the pad lock throughout:
/// it is quick, the model is only reached later through the journal file.
pub fn evening(brain: &Brain) -> Result<PassReport> {
    let _lock = crate::server::pad_lock(&brain.home)?;
    let content = load(brain)?;
    let start = processed_end(&content);
    let new = &content[start..];
    let mut rep = PassReport::default();
    if new.trim().is_empty() {
        return Ok(rep);
    }
    let now = brain.local(brain.now());
    let mut free: Vec<(Option<String>, String)> = vec![];
    let mut backlog = vec![];
    for line in parse(new) {
        let r = match line {
            Line::Task { text, theme } => {
                let proj = known_theme(brain, &theme)?
                    .filter(|(_, k)| k == "project")
                    .map(|(n, _)| format!(" +{}", n.replace(' ', "_")))
                    .unwrap_or_default();
                crate::tasks::add(brain, &format!("{text}{proj}")).map(|_| rep.tasks += 1)
            }
            Line::Idea { text, theme } => idea(brain, short_title(&text), &text, &theme).map(|_| rep.ideas += 1),
            Line::Question { text, theme } => {
                idea(brain, format!("Question : {}", short_title(&text)), &text, &theme).map(|_| rep.questions += 1)
            }
            Line::System(text) => {
                backlog.push(text);
                rep.backlog += 1;
                Ok(())
            }
            Line::Free { text, theme } => {
                free.push((theme, text));
                rep.free_lines += 1;
                Ok(())
            }
        };
        if let Err(e) = r {
            rep.warnings.push(format!("{e:#}"));
        }
    }
    if !backlog.is_empty() {
        let file = brain.vault().join(BACKLOG);
        let mut text = std::fs::read_to_string(&file).unwrap_or_else(|_| "# Backlog du système\n".into());
        if !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&format!("\n## {}\n\n", now.format("%d/%m/%Y")));
        for b in &backlog {
            text.push_str(&format!("- [ ] {b}\n"));
        }
        crate::util::atomic_write(&file, &text)?;
    }
    if !free.is_empty() {
        let rel = format!("journal/inbox/{}{NOTE_MARK}{}.md", now.format("%Y-%m-%d"), now.format("%H%M%S"));
        let mut body = format!("# Bloc-notes du {}\n", now.format("%d/%m/%Y"));
        let mut current: Option<&Option<String>> = None;
        for (theme, text) in &free {
            if current != Some(theme) {
                body.push_str(&match theme {
                    Some(t) => format!("\n## {t}\n\n"),
                    None => "\n".to_string(),
                });
                current = Some(theme);
            }
            body.push_str(text);
            body.push_str("\n\n");
        }
        let file = brain.vault().join(&rel);
        if file.exists() {
            bail!("{rel} already exists");
        }
        crate::util::atomic_write(&file, &body)?;
        rep.note = Some(rel);
    }
    // Marked processed at the end of what was read (any later addition stays below).
    let mut marked = content.clone();
    if !marked.ends_with('\n') {
        marked.push('\n');
    }
    marked.push_str(&format!("{SEP_START}{}{SEP_END}\n", now.format("%Y-%m-%d %H:%M")));
    crate::util::atomic_write(&path(brain), &marked)?;
    crate::db::kv_set(&brain.conn, "pad_processed_offset", &marked.len().to_string())?;
    crate::actions::log(&brain.conn, "system", "pad_pass", &rep.summary(), None)?;
    Ok(rep)
}

/// Is this vault-relative path a journal file made from the pad?
pub fn is_pad_note(rel: &str) -> bool {
    rel.starts_with("journal/inbox/") && rel.contains(NOTE_MARK)
}
