//! Voluntary, verifiable erasure. The unit of erasure is the journal block: it is what
//! produced memories, tasks and links. [`plan`] shows what would go (changes nothing),
//! [`run`] removes the blocks from the journals and from the database, deletes whatever
//! was derived from them (memories, tasks, links, orphan entities and their notes,
//! cached model answers, log entries and syntheses that quote them), compacts the
//! database and then checks the bytes on disk for what was asked to be forgotten.
//!
//! No model is ever called. Git history of the journal and database backups are not
//! rewritten silently: they are reported (backups can be deleted on request).

use crate::actions;
use crate::brain::Brain;
use crate::db::{DocKind, fts_delete};
use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// What to forget.
#[derive(Debug, Clone, PartialEq)]
pub enum Selector {
    /// Case-insensitive substring of a block's text (present in a journal or not).
    Text(String),
    /// The block of this journal (vault-relative path) that contains this 1-based line.
    Block { path: String, line: usize },
    /// The block this memory came from.
    Memory(i64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlanBlock {
    pub id: i64,
    pub path: String,
    pub line: usize,
    pub present: bool,
    pub preview: String,
    pub text: String,
    pub hash: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Plan {
    pub selector: Option<Selector>,
    pub blocks: Vec<PlanBlock>,
    pub memories: usize,
    pub tasks: usize,
    pub links: usize,
    /// Entities left with nothing once the blocks are gone.
    pub entities: usize,
    /// Note files (vault-relative) of those entities: the generated part goes, and the
    /// whole file when nothing written by hand remains.
    pub notes: Vec<String>,
    /// Items of declared types that live on but were filled in partly from these blocks:
    /// their fields are rebuilt from the remaining text, or reset when that is not possible.
    pub items: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Report {
    pub blocks: usize,
    pub memories: usize,
    pub tasks: usize,
    pub links: usize,
    pub entities: usize,
    pub actions: usize,
    pub syntheses: usize,
    pub journals_rewritten: Vec<String>,
    pub notes_deleted: Vec<String>,
    /// Notes kept because they hold text written by hand; only their generated part was removed.
    pub notes_stripped: Vec<String>,
    /// Items (declared types) whose fields were merged from forgotten text and had to be reset.
    pub items_reset: Vec<String>,
    /// Items whose fields were rebuilt from the remaining blocks.
    pub items_rebuilt: Vec<String>,
    /// Google Tasks lists of deleted projects: only the local record goes, the list stays in Google.
    pub remote_lists: Vec<String>,
    /// Steps that failed after the commit (the erasure itself is done; verification still ran).
    pub errors: Vec<String>,
    /// Places where the text is still readable (database, journals, vault files). Empty when clean.
    pub failures: Vec<String>,
    pub backups_with_text: Vec<String>,
    pub backups_deleted: Vec<String>,
    /// Set when the journal is a git repository: history still holds the text.
    pub git_notice: Option<String>,
}

fn preview(text: &str) -> String {
    let one: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    crate::util::truncate_chars(&one, 80)
}

fn block_rel(path: &str) -> String {
    let p = path.trim().trim_start_matches("./");
    let p = p.strip_prefix("vault/").unwrap_or(p);
    if p.contains('/') { p.to_string() } else { format!("journal/{p}") }
}

/// Blocks a selector designates: (id, path, line, present, text).
fn select(conn: &Connection, sel: &Selector) -> Result<Vec<PlanBlock>> {
    let all = |conn: &Connection, sql: &str, p: &[&dyn rusqlite::ToSql]| -> Result<Vec<PlanBlock>> {
        let mut st = conn.prepare(sql)?;
        let rows = st
            .query_map(p, |r| {
                let text: String = r.get(4)?;
                Ok(PlanBlock {
                    id: r.get(0)?,
                    path: r.get(1)?,
                    line: r.get::<_, i64>(2)? as usize,
                    present: r.get::<_, i64>(3)? != 0,
                    preview: preview(&text),
                    text,
                    hash: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    };
    const COLS: &str =
        "SELECT b.id, s.path, b.line, b.present, b.text, b.hash FROM blocks b JOIN sources s ON s.id=b.source_id";
    match sel {
        Selector::Text(t) => {
            let needle = t.trim().to_lowercase();
            if needle.is_empty() {
                bail!("nothing to look for: the text is empty");
            }
            let rows = all(conn, &format!("{COLS} ORDER BY s.path, b.line, b.id"), &[])?;
            Ok(rows.into_iter().filter(|b| b.text.to_lowercase().contains(&needle)).collect())
        }
        Selector::Block { path, line } => {
            let rows = all(
                conn,
                &format!("{COLS} WHERE s.path=?1 ORDER BY b.present DESC, b.line, b.id"),
                &[&block_rel(path)],
            )?;
            let line = *line;
            let inside = |b: &PlanBlock| line >= b.line && line < b.line + b.text.lines().count().max(1);
            let present: Vec<_> = rows.iter().filter(|b| b.present && inside(b)).cloned().collect();
            if !present.is_empty() {
                return Ok(present);
            }
            Ok(rows.into_iter().filter(|b| !b.present && b.line == line).collect())
        }
        Selector::Memory(id) => {
            let block: Option<Option<i64>> =
                conn.query_row("SELECT block_id FROM memories WHERE id=?1", [id], |r| r.get(0)).optional()?;
            match block {
                None => bail!("no memory #{id}"),
                Some(None) => {
                    bail!("memory #{id} has no source block (it was written by hand): nothing to erase by block")
                }
                Some(Some(b)) => all(conn, &format!("{COLS} WHERE b.id=?1"), &[&b]),
            }
        }
    }
}

fn mark_blocks(conn: &Connection, ids: &[i64]) -> Result<()> {
    conn.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS forget_blocks(id INTEGER PRIMARY KEY); DELETE FROM forget_blocks;",
    )?;
    for id in ids {
        conn.execute("INSERT INTO forget_blocks(id) VALUES (?1)", [id])?;
    }
    Ok(())
}

/// Entities touched by the marked blocks that nothing else keeps alive.
const CANDIDATES: &str = "SELECT me.entity_id FROM memory_entities me JOIN memories m ON m.id=me.memory_id
        WHERE m.block_id IN (SELECT id FROM forget_blocks)
     UNION SELECT src FROM links WHERE block_id IN (SELECT id FROM forget_blocks)
     UNION SELECT dst FROM links WHERE block_id IN (SELECT id FROM forget_blocks)
     UNION SELECT project_id FROM tasks WHERE block_id IN (SELECT id FROM forget_blocks) AND project_id IS NOT NULL";

const ORPHAN: &str = "NOT EXISTS (SELECT 1 FROM memory_entities me JOIN memories m ON m.id=me.memory_id
            WHERE me.entity_id=e.id AND (m.status='active' OR m.superseded_by IN (SELECT id FROM memories WHERE block_id IN (SELECT id FROM forget_blocks)))
              AND (m.block_id IS NULL OR m.block_id NOT IN (SELECT id FROM forget_blocks)))
     AND NOT EXISTS (SELECT 1 FROM links l WHERE (l.src=e.id OR l.dst=e.id) AND (l.block_id IS NULL OR l.block_id NOT IN (SELECT id FROM forget_blocks)))
     AND NOT EXISTS (SELECT 1 FROM tasks t WHERE t.project_id=e.id AND (t.block_id IS NULL OR t.block_id NOT IN (SELECT id FROM forget_blocks)))";

fn orphans(conn: &Connection) -> Result<Vec<i64>> {
    let sql = format!("SELECT e.id FROM entities e WHERE e.id IN ({CANDIDATES}) AND {ORPHAN}");
    let ids = conn.prepare(&sql)?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<Vec<i64>>>()?;
    Ok(ids)
}

/// Entities of declared items that the marked blocks mention (from their stored extractions).
fn forgotten_items(conn: &Connection) -> Result<Vec<i64>> {
    let raw: Vec<String> = conn
        .prepare("SELECT x.items FROM block_extractions x WHERE x.block_id IN (SELECT id FROM forget_blocks)")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut out = vec![];
    for r in raw {
        for it in serde_json::from_str::<Vec<serde_json::Value>>(&r).unwrap_or_default() {
            if it["t"] == "item"
                && let Some(title) = it["title"].as_str()
                && let Some(id) = conn
                    .query_row(
                        "SELECT e.id FROM entities e JOIN items i ON i.entity_id=e.id WHERE e.norm=?1",
                        [crate::util::norm_name(title)],
                        |r| r.get::<_, i64>(0),
                    )
                    .optional()?
                && !out.contains(&id)
            {
                out.push(id);
            }
        }
    }
    Ok(out)
}

/// Rebuild the fields of an item from the blocks that remain (no model): the stored
/// extractions replayed in order, with the merge the ingest uses. The memories of those
/// blocks get the text that matches. Returns false when no remaining block mentions it.
fn rebuild_item(conn: &Connection, entity: i64) -> Result<bool> {
    let (norm, kind): (String, String) = conn.query_row(
        "SELECT e.norm, i.type FROM entities e JOIN items i ON i.entity_id=e.id WHERE e.id=?1",
        [entity],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let rows: Vec<(i64, String)> = conn
        .prepare(
            "SELECT b.id, x.items FROM block_extractions x JOIN blocks b ON b.id=x.block_id
             JOIN sources s ON s.id=b.source_id WHERE b.present=1 ORDER BY s.entry_date, s.path, b.line",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut props = serde_json::Map::new();
    let mut found = false;
    for (block, raw) in rows {
        for it in serde_json::from_str::<Vec<serde_json::Value>>(&raw).unwrap_or_default() {
            let (Some(title), Some(fields)) = (it["title"].as_str(), it["fields"].as_object()) else { continue };
            if it["t"] != "item" || it["type"] != kind.as_str() || crate::util::norm_name(title) != norm {
                continue;
            }
            found = true;
            crate::memory::merge_item_fields(&mut props, fields);
            let content = crate::memory::item_summary(&kind, title, &props);
            let hash = crate::util::sha256_hex(&format!("item:{}", crate::util::normalize(&content)));
            let mems: Vec<i64> = conn
                .prepare(
                    "SELECT m.id FROM memories m JOIN memory_entities me ON me.memory_id=m.id
                     WHERE m.kind='item' AND m.block_id=?1 AND me.entity_id=?2",
                )?
                .query_map(params![block, entity], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for m in mems {
                conn.execute("UPDATE memories SET content=?2, norm_hash=?3 WHERE id=?1", params![m, content, hash])?;
                crate::memory::reindex_memory(conn, m)?;
            }
        }
    }
    if found {
        conn.execute(
            "UPDATE items SET props=?2 WHERE entity_id=?1",
            params![entity, serde_json::Value::Object(props).to_string()],
        )?;
    }
    Ok(found)
}

fn count(conn: &Connection, sql: &str) -> Result<usize> {
    Ok(conn.query_row(sql, [], |r| r.get::<_, i64>(0))? as usize)
}

/// Dry run: what erasing the selected blocks would remove. Changes nothing.
pub fn plan(brain: &Brain, sel: &Selector) -> Result<Plan> {
    let blocks = select(&brain.conn, sel)?;
    let mut p = Plan { selector: Some(sel.clone()), ..Default::default() };
    if !blocks.is_empty() {
        let c = &brain.conn;
        mark_blocks(c, &blocks.iter().map(|b| b.id).collect::<Vec<_>>())?;
        p.memories = count(c, "SELECT count(*) FROM memories WHERE block_id IN (SELECT id FROM forget_blocks)")?;
        p.tasks = count(c, "SELECT count(*) FROM tasks WHERE block_id IN (SELECT id FROM forget_blocks)")?;
        p.links = count(c, "SELECT count(*) FROM links WHERE block_id IN (SELECT id FROM forget_blocks)")?;
        let ids = orphans(c)?;
        p.entities = ids.len();
        for e in forgotten_items(c)? {
            if !ids.contains(&e) {
                p.items.push(c.query_row("SELECT name FROM entities WHERE id=?1", [e], |r| r.get(0))?);
            }
        }
        for id in ids {
            let (k, n): (String, String) =
                c.query_row("SELECT kind, name FROM entities WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            let f = crate::notes::note_path(brain, &k, &n);
            if f.exists() {
                p.notes.push(f.strip_prefix(brain.vault()).unwrap_or(&f).to_string_lossy().into_owned());
            }
        }
        c.execute_batch("DROP TABLE IF EXISTS forget_blocks")?;
    }
    p.blocks = blocks;
    Ok(p)
}

/// Remove the line ranges of `blocks` (1-based start line, block text) from a journal.
/// Each text line is matched against the file (blank lines between them are skipped)
/// before anything is removed; `None` means the file does not match what was recorded.
pub fn remove_blocks(content: &str, blocks: &[(usize, &str)]) -> Option<String> {
    let lines: Vec<&str> = content.split_inclusive('\n').collect();
    let blank = |l: &str| l.trim().is_empty();
    let mut ranges: Vec<(usize, usize)> = vec![];
    for (line, text) in blocks {
        let start = line.checked_sub(1)?;
        let mut i = start;
        for (k, t) in text.lines().enumerate() {
            if t.trim().is_empty() {
                continue;
            }
            if k > 0 {
                while lines.get(i).is_some_and(|l| blank(l)) {
                    i += 1;
                }
            }
            if lines.get(i)?.trim() != t.trim() {
                return None;
            }
            i += 1;
        }
        ranges.push((start, i));
    }
    ranges.sort();
    let mut gone = vec![false; lines.len()];
    for (s, e) in &ranges {
        for g in gone.iter_mut().take(*e).skip(*s) {
            *g = true;
        }
        // Do not leave a double blank line where the block was.
        let before_blank = *s == 0 || lines.get(s - 1).is_some_and(|l| blank(l));
        if before_blank && lines.get(*e).is_some_and(|l| blank(l)) {
            gone[*e] = true;
        }
        if *e >= lines.len() {
            // At the end of the file: no blank lines left dangling either.
            let mut i = *s;
            while i > 0 && blank(lines[i - 1]) {
                gone[i - 1] = true;
                i -= 1;
            }
        }
    }
    Some(lines.iter().zip(&gone).filter(|(_, g)| !**g).map(|(l, _)| *l).collect())
}

fn lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace('\0', "")
}

/// ASCII-lowercased bytes with every run of whitespace collapsed to one space.
fn squash(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut space = false;
    for b in bytes {
        if b.is_ascii_whitespace() {
            space = true;
        } else {
            if space && !out.is_empty() {
                out.push(b' ');
            }
            space = false;
            out.push(b.to_ascii_lowercase());
        }
    }
    out
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

/// Does `bytes` hold any needle (ignoring case and whitespace differences)?
fn holds(bytes: &[u8], needles: &[String]) -> Option<String> {
    let hay = squash(bytes);
    needles
        .iter()
        .find(|n| contains(&hay, &squash(n.as_bytes())) || contains(&hay, &squash(n.to_lowercase().as_bytes())))
        .cloned()
}

/// Strings whose presence on disk means the text was not forgotten: the user's own text
/// for a text selector, each block's whole text and its long lines. Anything that a block
/// which stays also contains is left out, or it would flag (and delete backups for) text
/// that legitimately remains.
fn needles(conn: &Connection, sel: &Selector, blocks: &[PlanBlock]) -> Result<Vec<String>> {
    let mut out = BTreeSet::new();
    for b in blocks {
        out.insert(b.text.trim().to_string());
        out.extend(b.text.lines().map(str::trim).filter(|l| l.chars().count() >= 30).map(str::to_string));
    }
    let remaining: Vec<Vec<u8>> = conn
        .prepare("SELECT text FROM blocks WHERE present=1 AND id NOT IN (SELECT id FROM forget_blocks)")?
        .query_map([], |r| r.get::<_, String>(0))?
        .map(|t| t.map(|t| squash(t.as_bytes())))
        .collect::<rusqlite::Result<_>>()?;
    out.retain(|n| {
        let q = squash(n.as_bytes());
        !q.is_empty() && !remaining.iter().any(|r| contains(r, &q))
    });
    if let Selector::Text(t) = sel {
        out.insert(t.trim().to_string());
    }
    out.retain(|n| !n.is_empty());
    Ok(out.into_iter().collect())
}

fn files_under(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(root) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if e.file_name() == ".git" {
            continue;
        }
        if p.is_dir() {
            files_under(&p, out);
        } else {
            out.push(p);
        }
    }
}

/// `text` without its generated region (`sb:begin` .. `sb:end`), if it has one.
fn strip_region(text: &str) -> Option<String> {
    let a = text.find("<!-- sb:begin")?;
    let b = a + text[a..].find(crate::notes::END)? + crate::notes::END.len();
    Some(format!("{}{}", &text[..a], &text[b..]))
}

/// A note with its generated part removed holds nothing of the user's: only the
/// frontmatter and the title that were created with it.
fn is_blank_note(stripped: &str) -> bool {
    let mut rest = stripped.trim_start();
    if let Some(r) = rest.strip_prefix("---")
        && let Some(end) = r.find("\n---")
    {
        rest = r[end + 4..].trim_start();
    }
    let mut lines = rest.lines().map(str::trim).filter(|l| !l.is_empty());
    match lines.next() {
        None => true,
        Some(l) => l.starts_with("# ") && lines.next().is_none(),
    }
}

enum NoteFate {
    Deleted,
    Stripped,
    Untouched,
}

/// Take the generated content out of a note file: delete the file when nothing else is in it.
fn scrub_note(path: &Path) -> Result<NoteFate> {
    let Ok(bytes) = std::fs::read(path) else { return Ok(NoteFate::Untouched) };
    let text = lossy(&bytes);
    let Some(stripped) = strip_region(&text) else { return Ok(NoteFate::Untouched) };
    if is_blank_note(&stripped) {
        std::fs::remove_file(path)?;
        Ok(NoteFate::Deleted)
    } else {
        crate::util::atomic_write(path, &stripped)?;
        Ok(NoteFate::Stripped)
    }
}

/// Ids an undo operation would act on: (memories, tasks, sessions, entities, blocks).
type Refs = (Vec<i64>, Vec<i64>, Vec<i64>, Vec<i64>, Vec<i64>);

fn undo_refs(u: &actions::Undo) -> Refs {
    use actions::Undo::*;
    let row_id = |r: &Vec<(String, serde_json::Value)>| r.iter().find(|(c, _)| c == "id").and_then(|(_, v)| v.as_i64());
    let mut r: Refs = Default::default();
    match u {
        CancelTask { id } => r.1.push(*id),
        RestoreTask { snapshot } => {
            r.1.push(snapshot.id);
            r.3.extend(snapshot.project_id);
        }
        RetractMemories { ids } => r.0.extend(ids),
        Unsupersede { old, new } => r.0.extend([*old, *new]),
        CancelSessions { ids } | RestoreSessions { ids } => r.2.extend(ids),
        // Routine blocks and calendar writes hold no memory, task or note.
        CancelRoutineBlocks { .. } | RestoreRoutineBlocks { .. } | AgendaEvent { .. } => {}
        RemoveLinks { links } => r.3.extend(links.iter().flat_map(|l| [l.0, l.1])),
        RestoreLinks { links } => {
            r.3.extend(links.iter().flat_map(|l| [l.0, l.1]));
            r.4.extend(links.iter().filter_map(|l| l.3));
        }
        RestoreItem { entity, memory, .. } => {
            r.3.push(*entity);
            r.0.extend(memory);
        }
        RestoreDeletedTask { task, sessions } => {
            r.1.extend(row_id(task));
            r.2.extend(sessions.iter().filter_map(row_id));
            r.4.extend(task.iter().find(|(c, _)| c == "block_id").and_then(|(_, v)| v.as_i64()));
        }
    }
    r
}

fn note_file(brain: &Brain, kind: &str, name: &str) -> PathBuf {
    crate::notes::note_path(brain, kind, name)
}

fn archive_file(brain: &Brain, note: &Path) -> PathBuf {
    brain.vault().join("archive").join(note.file_name().unwrap_or_default())
}

/// The first 60 characters of `s` when it has at least 20: what survives the truncation
/// of log summaries.
fn prefix(s: &str) -> Option<String> {
    let one = s.split_whitespace().collect::<Vec<_>>().join(" ");
    (one.chars().count() >= 20).then(|| one.chars().take(60).collect())
}

/// Erase the planned blocks and everything derived from them. See the module docs.
///
/// The database changes and the journal rewrites succeed or fail together: the journals
/// are written before the commit, and restored if the commit (or any step before it) fails.
/// Steps after the commit (notes, compaction) report their failure in [`Report::errors`]
/// and the verification still runs.
pub fn run(brain: &Brain, plan: &Plan, delete_backups: bool) -> Result<Report> {
    let conn = &brain.conn;
    let sel = plan.selector.clone().context("the plan has no selector")?;
    let mut rep = Report::default();
    if plan.blocks.is_empty() {
        return Ok(rep);
    }
    conn.execute_batch("PRAGMA secure_delete=ON")?;

    // Bring the database up to date with the journals (no model), then work from the
    // blocks as they are now: a block edited since the plan is no longer the same text.
    let mut scan = crate::ingest::IngestReport::default();
    let paths: BTreeSet<String> = plan.blocks.iter().filter(|b| b.present).map(|b| b.path.clone()).collect();
    for p in &paths {
        let f = brain.vault().join(p);
        if f.exists() {
            crate::ingest::sync_file(brain, &f, &mut scan)?;
        }
    }
    let mut blocks: Vec<PlanBlock> = vec![];
    for b in &plan.blocks {
        let row: Option<(i64, i64)> = conn
            .query_row("SELECT line, present FROM blocks WHERE id=?1", [b.id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        if let Some((line, present)) = row {
            blocks.push(PlanBlock { line: line as usize, present: present != 0, ..b.clone() });
        }
    }
    let ids: Vec<i64> = blocks.iter().map(|b| b.id).collect();
    mark_blocks(conn, &ids)?;
    let result = erase(brain, &sel, &blocks, &ids, &mut rep);
    let _ = conn.execute_batch("DROP TABLE IF EXISTS forget_blocks");
    let needles = result?;

    // Rescan the rewritten journals (no model) so the remaining blocks stay consistent.
    for rel in &rep.journals_rewritten {
        if let Err(e) = crate::ingest::sync_file(brain, &brain.vault().join(rel), &mut scan) {
            rep.errors.push(format!("rescanning {rel}: {e:#}"));
        }
    }
    if let Err(e) = crate::notes::regenerate_dirty(brain) {
        rep.errors.push(format!("regenerating notes: {e:#}"));
    }
    // Compact: drop deleted index entries, empty the WAL, rewrite the file.
    for sql in ["INSERT INTO fts(fts) VALUES('optimize')", "VACUUM"] {
        if let Err(e) = conn.execute_batch(sql) {
            rep.errors.push(format!("{sql}: {e}"));
        }
        if let Err(e) = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())) {
            rep.errors.push(format!("checkpoint: {e}"));
        }
    }

    verify(brain, &needles, delete_backups, &mut rep);

    let logged = actions::log(
        conn,
        "user",
        "forget",
        &format!(
            "forgot {} block(s): {} memories, {} tasks, {} links, {} entities, {} log entries, {} syntheses",
            rep.blocks, rep.memories, rep.tasks, rep.links, rep.entities, rep.actions, rep.syntheses
        ),
        None,
    );
    if let Err(e) = logged {
        rep.errors.push(format!("logging: {e:#}"));
    }
    Ok(rep)
}

/// The transactional part of [`run`]: database deletions and journal rewrites, atomically.
/// Returns the needles to verify.
fn erase(brain: &Brain, sel: &Selector, blocks: &[PlanBlock], ids: &[i64], rep: &mut Report) -> Result<Vec<String>> {
    let conn = &brain.conn;
    let needles = needles(conn, sel, blocks)?;

    // Plan the journal rewrites first: nothing changes if a file does not match. Every
    // copy of a forgotten paragraph in the file goes (identical text is one block hash).
    let mut by_file: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for b in blocks.iter().filter(|b| b.present) {
        by_file.entry(b.path.as_str()).or_default().insert(b.hash.as_str());
    }
    let mut rewrites: Vec<(PathBuf, Vec<u8>, String, String)> = vec![]; // file, original bytes, new text, rel
    for (path, hashes) in &by_file {
        let file = brain.vault().join(path);
        let original = std::fs::read(&file).with_context(|| format!("reading {}", file.display()))?;
        let content = lossy(&original);
        let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let parsed = crate::journal::parse(&content, stem);
        let targets: Vec<(usize, &str)> = parsed
            .blocks
            .iter()
            .filter(|b| hashes.contains(b.hash.as_str()))
            .map(|b| (b.line, b.text.as_str()))
            .collect();
        let mismatch = || {
            format!(
                "{path} does not match what was recorded for the block(s); nothing was changed (run `sb ingest --offline`, then retry)"
            )
        };
        let found: BTreeSet<&str> =
            parsed.blocks.iter().map(|b| b.hash.as_str()).filter(|h| hashes.contains(h)).collect();
        if found.len() != hashes.len() {
            bail!(mismatch());
        }
        let new = remove_blocks(&content, &targets).with_context(mismatch)?;
        rewrites.push((file, original, new, path.to_string()));
    }

    // What the log, the syntheses and the calendar may quote, collected before deleting.
    let mut contents: Vec<String> = blocks.iter().map(|b| b.text.clone()).collect();
    let mut titles: Vec<String> = vec![];
    for id in ids {
        let mut st = conn.prepare("SELECT content FROM memories WHERE block_id=?1")?;
        contents.extend(st.query_map([id], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?);
        let mut st = conn.prepare("SELECT title FROM tasks WHERE block_id=?1")?;
        titles.extend(st.query_map([id], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?);
    }
    contents.extend(titles.iter().cloned());
    let prefixes: Vec<String> = contents.iter().filter_map(|c| prefix(c)).collect();
    let dates: Vec<String> = {
        let mut st =
            conn.prepare("SELECT s.entry_date FROM blocks b JOIN sources s ON s.id=b.source_id WHERE b.id=?1")?;
        let mut v = vec![];
        for id in ids {
            if let Some(d) = st.query_row([id], |r| r.get::<_, Option<String>>(0)).optional()?.flatten() {
                v.push(d);
            }
        }
        v
    };
    let ints = |sql: &str| -> Result<Vec<i64>> {
        Ok(conn.prepare(sql)?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<Vec<i64>>>()?)
    };
    let session_events: Vec<String> = {
        let mut st = conn.prepare(
            "SELECT s.gcal_id FROM sessions s JOIN tasks t ON t.id=s.task_id
             WHERE s.gcal_id IS NOT NULL AND t.block_id IN (SELECT id FROM forget_blocks)",
        )?;
        st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    let item_entities = forgotten_items(conn)?;
    let mem_ids = ints("SELECT id FROM memories WHERE block_id IN (SELECT id FROM forget_blocks)")?;
    let task_ids = ints("SELECT id FROM tasks WHERE block_id IN (SELECT id FROM forget_blocks)")?;
    let session_ids = ints(
        "SELECT s.id FROM sessions s JOIN tasks t ON t.id=s.task_id WHERE t.block_id IN (SELECT id FROM forget_blocks)",
    )?;
    let mem_entities = ints(
        "SELECT DISTINCT me.entity_id FROM memory_entities me JOIN memories m ON m.id=me.memory_id WHERE m.block_id IN (SELECT id FROM forget_blocks)",
    )?;
    let affected = ints(&format!("SELECT DISTINCT * FROM ({CANDIDATES})"))?;
    let entity_info: BTreeMap<i64, (String, String, String)> = {
        let mut st = conn.prepare("SELECT id, kind, name, status FROM entities")?;
        st.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?))))?.collect::<rusqlite::Result<_>>()?
    };
    let note_of = |id: i64| entity_info.get(&id).map(|(k, n, _)| note_file(brain, k, n));
    // Note paths depend on the items table, which is about to change.
    let note_paths: BTreeMap<i64, PathBuf> = affected.iter().filter_map(|e| note_of(*e).map(|p| (*e, p))).collect();

    let mut written: Vec<(PathBuf, Vec<u8>)> = vec![];
    let mut synth_files: Vec<PathBuf> = vec![];
    let mut orphan_ids: Vec<i64> = vec![];
    let tx = conn.unchecked_transaction()?;
    let res = (|| -> Result<()> {
        // Memories that a forgotten one had replaced (a duplicate merged into the oldest, a
        // superseded profile value) come back instead of staying buried.
        let forgotten: BTreeMap<i64, (String, Option<i64>)> = {
            let mut st = tx.prepare(
                "SELECT id, status, superseded_by FROM memories WHERE block_id IN (SELECT id FROM forget_blocks)",
            )?;
            st.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?.collect::<rusqlite::Result<_>>()?
        };
        let replaced: Vec<(i64, i64)> = {
            let mut st = tx.prepare(
                "SELECT id, superseded_by FROM memories WHERE superseded_by IN (SELECT id FROM memories WHERE block_id IN (SELECT id FROM forget_blocks))
                   AND (block_id IS NULL OR block_id NOT IN (SELECT id FROM forget_blocks))",
            )?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?
        };
        for (m, by) in replaced {
            // Follow the chain past forgotten memories: a forgotten one that was still active
            // gives the place back; otherwise the memory is now replaced by the next survivor
            // (a profile key never ends up with two active values), or by nobody.
            let (mut cur, mut revive, mut next) = (by, false, None);
            for _ in 0..64 {
                match forgotten.get(&cur) {
                    Some((status, _)) if status == "active" => {
                        revive = true;
                        break;
                    }
                    Some((_, Some(n))) => cur = *n,
                    Some((_, None)) => break,
                    None => {
                        next = Some(cur);
                        break;
                    }
                }
            }
            if revive {
                tx.execute("UPDATE memories SET status='active', superseded_by=NULL WHERE id=?1", [m])?;
                crate::memory::reindex_memory(&tx, m)?;
            } else {
                tx.execute("UPDATE memories SET superseded_by=?2 WHERE id=?1", params![m, next])?;
            }
        }
        orphan_ids = orphans(&tx)?;
        for m in &mem_ids {
            fts_delete(&tx, DocKind::Memory, *m)?;
        }
        tx.execute("UPDATE memories SET superseded_by=NULL WHERE superseded_by IN (SELECT id FROM memories WHERE block_id IN (SELECT id FROM forget_blocks))", [])?;
        tx.execute("DELETE FROM memory_entities WHERE memory_id IN (SELECT id FROM memories WHERE block_id IN (SELECT id FROM forget_blocks))", [])?;
        rep.memories = tx.execute("DELETE FROM memories WHERE block_id IN (SELECT id FROM forget_blocks)", [])?;

        for t in &task_ids {
            crate::tasks::purge_rows(&tx, *t)?;
        }
        // The calendar's copy of the session titles: by event id, or the exact title.
        for ev in &session_events {
            tx.execute("UPDATE busy SET title=NULL WHERE source=?1", [format!("sbcal:{ev}")])?;
        }
        for title in &titles {
            tx.execute("UPDATE busy SET title=NULL WHERE title IS NOT NULL AND lower(title)=lower(?1)", [title])?;
        }
        rep.tasks = task_ids.len();
        rep.links = tx.execute("DELETE FROM links WHERE block_id IN (SELECT id FROM forget_blocks)", [])?;
        tx.execute("DELETE FROM block_extractions WHERE block_id IN (SELECT id FROM forget_blocks)", [])?;
        for id in ids {
            fts_delete(&tx, DocKind::Block, *id)?;
        }

        // Entities nothing keeps alive any more, with their rows.
        for e in &orphan_ids {
            tx.execute("DELETE FROM memory_entities WHERE entity_id=?1", [e])?;
            tx.execute("DELETE FROM items WHERE entity_id=?1", [e])?;
            let lists: Vec<String> = {
                let mut st = tx.prepare("SELECT name FROM gtask_lists WHERE project_id=?1")?;
                st.query_map([e], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
            };
            rep.remote_lists.extend(lists);
            tx.execute("DELETE FROM gtask_lists WHERE project_id=?1", [e])?;
            tx.execute("DELETE FROM kv WHERE key=?1", [format!("summary_src:{e}")])?;
            fts_delete(&tx, DocKind::Entity, *e)?;
            tx.execute("DELETE FROM entities WHERE id=?1", [e])?;
        }
        rep.entities = orphan_ids.len();
        // The others may carry paraphrases of the forgotten text: summary, merged item fields.
        for e in affected.iter().filter(|e| !orphan_ids.contains(e)) {
            tx.execute("UPDATE entities SET dirty=1 WHERE id=?1", [e])?;
        }
        for e in mem_entities.iter().filter(|e| !orphan_ids.contains(e)) {
            tx.execute("UPDATE entities SET summary=NULL, dirty=1 WHERE id=?1", [e])?;
            tx.execute("DELETE FROM kv WHERE key=?1", [format!("summary_src:{e}")])?;
        }
        crate::db::kv_set(&tx, "profile_dirty", "1")?;
        rep.blocks = tx.execute("DELETE FROM blocks WHERE id IN (SELECT id FROM forget_blocks)", [])?;
        // Fields merged from several mentions: replay what remains, or start over.
        for e in item_entities.iter().filter(|e| !orphan_ids.contains(e)) {
            let name = entity_info.get(e).map(|(_, n, _)| n.clone()).unwrap_or_default();
            if rebuild_item(&tx, *e)? {
                rep.items_rebuilt.push(name);
            } else if tx.execute("UPDATE items SET props='{}' WHERE entity_id=?1 AND props != '{}'", [e])? > 0 {
                rep.items_reset.push(name);
            }
            tx.execute("UPDATE entities SET dirty=1 WHERE id=?1", [e])?;
        }

        // The action log: by the ids an undo would act on (ids are reused, a stale undo
        // could hit a new row) and by what the summary quotes; the model's cached answers
        // and the syntheses that quote the text or cover the days of the forgotten entries.
        let (set_m, set_t, set_s) = (
            mem_ids.iter().copied().collect::<BTreeSet<_>>(),
            task_ids.iter().copied().collect::<BTreeSet<_>>(),
            session_ids.iter().copied().collect::<BTreeSet<_>>(),
        );
        let set_b: BTreeSet<i64> = ids.iter().copied().collect();
        let set_e: BTreeSet<i64> = orphan_ids.iter().copied().collect();
        let rows: Vec<(i64, String, Option<String>)> = tx
            .prepare("SELECT id, summary, undo FROM actions")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (id, summary, undo) in rows {
            let by_id = undo.and_then(|u| serde_json::from_str::<actions::Undo>(&u).ok()).is_some_and(|u| {
                let (m, t, s, e, b) = undo_refs(&u);
                b.iter().any(|x| set_b.contains(x))
                    || m.iter().any(|x| set_m.contains(x))
                    || t.iter().any(|x| set_t.contains(x))
                    || s.iter().any(|x| set_s.contains(x))
                    || e.iter().any(|x| set_e.contains(x))
            });
            let low = summary.to_lowercase();
            if by_id || prefixes.iter().any(|p| low.contains(&p.to_lowercase())) {
                tx.execute("DELETE FROM actions WHERE id=?1", [id])?;
                rep.actions += 1;
            }
        }
        tx.execute("DELETE FROM llm_cache", [])?;
        let mut syn: BTreeSet<(String, String)> = BTreeSet::new();
        {
            let mut by_text =
                tx.prepare("SELECT period, start FROM syntheses WHERE instr(lower(content), lower(?1)) > 0")?;
            for p in &prefixes {
                syn.extend(
                    by_text.query_map([p], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?,
                );
            }
            let mut by_date = tx.prepare("SELECT period, start FROM syntheses WHERE start <= ?1 AND end >= ?1")?;
            for d in &dates {
                syn.extend(
                    by_date.query_map([d], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?,
                );
            }
        }
        for (period, start) in &syn {
            tx.execute("DELETE FROM syntheses WHERE period=?1 AND start=?2", params![period, start])?;
            if let (Ok(p), Some(d)) = (crate::synth::Period::parse(period), crate::util::parse_date(start)) {
                synth_files.push(crate::synth::path(brain, p, d));
            }
        }
        rep.syntheses = syn.len();

        // The journals, before the commit: if one cannot be written, nothing is kept.
        for (file, original, new, rel) in &rewrites {
            crate::util::atomic_write(file, new)?;
            written.push((file.clone(), original.clone()));
            rep.journals_rewritten.push(rel.clone());
        }
        tx.commit()?;
        Ok(())
    })();
    if let Err(e) = res {
        for (file, original) in &written {
            let _ = std::fs::write(file, original);
        }
        *rep = Report::default();
        return Err(e);
    }

    for f in synth_files {
        let _ = std::fs::remove_file(f);
    }

    // Notes of deleted entities go for good (archiving would keep the content); what the
    // user wrote outside the generated region stays. Entities that live on but are archived
    // are not regenerated, so their generated part goes too.
    let rel = |p: &Path| p.strip_prefix(brain.vault()).unwrap_or(p).to_string_lossy().into_owned();
    let mut scrub: Vec<PathBuf> = vec![];
    for e in &orphan_ids {
        if let Some(p) = note_paths.get(e) {
            scrub.extend([p.clone(), archive_file(brain, p)]);
        }
    }
    for e in mem_entities.iter().filter(|e| !orphan_ids.contains(e)) {
        if entity_info.get(e).is_some_and(|(_, _, st)| st == "archived")
            && let Some(p) = note_paths.get(e)
        {
            scrub.extend([p.clone(), archive_file(brain, p)]);
        }
    }
    for p in scrub {
        match scrub_note(&p) {
            Ok(NoteFate::Deleted) => rep.notes_deleted.push(rel(&p)),
            Ok(NoteFate::Stripped) => rep.notes_stripped.push(rel(&p)),
            Ok(NoteFate::Untouched) => {}
            Err(e) => rep.errors.push(format!("note {}: {e:#}", rel(&p))),
        }
    }
    Ok(needles)
}

/// Look for the needles in the database files, the vault, the backups and the git history.
fn verify(brain: &Brain, needles: &[String], delete_backups: bool, rep: &mut Report) {
    let db = brain.home.join("data/brain.db");
    let mut wal = db.clone().into_os_string();
    wal.push("-wal");
    for f in [db, PathBuf::from(wal)] {
        if let Ok(b) = std::fs::read(&f)
            && holds(&b, needles).is_some()
        {
            rep.failures
                .push(format!("{} still contains the text", f.strip_prefix(&brain.home).unwrap_or(&f).display()));
        }
    }
    let mut files = vec![];
    files_under(&brain.vault(), &mut files);
    files.sort();
    for f in files {
        if let Ok(b) = std::fs::read(&f)
            && holds(&b, needles).is_some()
        {
            rep.failures
                .push(format!("{} still contains the text", f.strip_prefix(brain.vault()).unwrap_or(&f).display()));
        }
    }
    let dir = brain.home.join("data/backups");
    if let Ok(rd) = std::fs::read_dir(&dir) {
        let mut backups: Vec<PathBuf> =
            rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "db")).collect();
        backups.sort();
        for f in backups {
            let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if std::fs::read(&f).is_ok_and(|b| holds(&b, needles).is_some()) {
                if delete_backups && std::fs::remove_file(&f).is_ok() {
                    rep.backups_deleted.push(name);
                } else {
                    rep.backups_with_text.push(name);
                }
            }
        }
    }
    for g in [brain.vault().join("journal/.git"), brain.vault().join(".git")] {
        if g.exists() {
            let root = g.parent().unwrap_or(&g);
            rep.git_notice = Some(format!(
                "git history of {} still holds the text; it is not rewritten. To purge it, use for example: \
                 git -C {} filter-repo --replace-text <file listing the text> (then force-push and delete other clones)",
                root.display(),
                root.display()
            ));
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_a_block_and_the_blank_line_it_leaves() {
        let c = "# Day\n\nfirst\n\nsecret one\ncontinued\n\nlast\n";
        let out = remove_blocks(c, &[(5, "secret one\ncontinued")]).unwrap();
        assert_eq!(out, "# Day\n\nfirst\n\nlast\n");
        assert_eq!(remove_blocks(c, &[(3, "first"), (8, "last")]).unwrap(), "# Day\n\nsecret one\ncontinued\n");
    }

    #[test]
    fn refuses_a_file_that_does_not_match() {
        assert!(remove_blocks("a\nb\n", &[(2, "other")]).is_none());
        assert!(remove_blocks("a\n", &[(4, "a")]).is_none());
    }

    #[test]
    fn merged_list_blocks_with_a_blank_gap_match() {
        let c = "1. one\n\n\n2. two\nkeep\n";
        let out = remove_blocks(c, &[(1, "1. one\n\n2. two")]).unwrap();
        assert_eq!(out, "keep\n");
    }

    #[test]
    fn needles_are_found_whatever_the_case() {
        assert!(holds(b"my SECRET plan", &["secret plan".to_string()]).is_some());
        assert!(holds(b"nothing here", &["secret plan".to_string()]).is_none());
    }

    #[test]
    fn needles_skip_text_that_other_blocks_still_hold() {
        let b = crate::brain::Brain::open_with(
            tempfile::tempdir().unwrap().path(),
            crate::config::Config { timezone: "UTC".into(), ..Default::default() },
            crate::inference::Provider::None,
            chrono::Utc::now(),
        )
        .unwrap();
        let shared = "a long shared line that appears in two different blocks";
        b.conn.execute("INSERT INTO sources(id, path, updated_at) VALUES (1,'journal/a.md','t')", []).unwrap();
        for (id, text) in [(1, format!("keep\n{shared}")), (2, format!("secret start\n{shared}"))] {
            b.conn
                .execute(
                    "INSERT INTO blocks(id, source_id, hash, text, line, status, first_seen) VALUES (?1,1,?2,?3,?1,'extracted','t')",
                    params![id, format!("h{id}"), text],
                )
                .unwrap();
        }
        mark_blocks(&b.conn, &[2]).unwrap();
        let gone = select(&b.conn, &Selector::Block { path: "a.md".into(), line: 2 }).unwrap();
        let n = needles(&b.conn, &Selector::Block { path: "a.md".into(), line: 2 }, &gone).unwrap();
        assert_eq!(n, vec![format!("secret start\n{shared}")], "the shared line is not a needle");
        let n = needles(&b.conn, &Selector::Text("SHARED line".into()), &gone).unwrap();
        assert!(n.contains(&"SHARED line".to_string()), "the user's own text always is");
    }

    #[test]
    fn selectors_match_blocks() {
        let b = crate::brain::Brain::open_with(
            tempfile::tempdir().unwrap().path(),
            crate::config::Config { timezone: "UTC".into(), ..Default::default() },
            crate::inference::Provider::None,
            chrono::Utc::now(),
        )
        .unwrap();
        b.conn.execute("INSERT INTO sources(id, path, updated_at) VALUES (1,'journal/a.md','t')", []).unwrap();
        for (id, line, text, present) in [(1, 3, "Hello World", 1), (2, 9, "two\nlines", 1), (3, 9, "gone text", 0)] {
            b.conn
                .execute(
                    "INSERT INTO blocks(id, source_id, hash, text, line, status, present, first_seen) VALUES (?1,1,?2,?3,?4,'extracted',?5,'t')",
                    params![id, format!("h{id}"), text, line, present],
                )
                .unwrap();
        }
        let ids = |s: Selector| select(&b.conn, &s).unwrap().into_iter().map(|b| b.id).collect::<Vec<_>>();
        assert_eq!(ids(Selector::Text("hello w".into())), vec![1]);
        assert_eq!(ids(Selector::Text("TEXT".into())), vec![3], "absent blocks count");
        assert_eq!(ids(Selector::Block { path: "vault/journal/a.md".into(), line: 10 }), vec![2], "inside the block");
        assert_eq!(ids(Selector::Block { path: "a.md".into(), line: 3 }), vec![1]);
        assert!(select(&b.conn, &Selector::Text("  ".into())).is_err());
        assert!(select(&b.conn, &Selector::Memory(99)).is_err());
    }
}
