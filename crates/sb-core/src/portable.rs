//! Portable memory: what the model extracted from each journal block, plus what the
//! user changed since, as JSON Lines keyed by stable identifiers (journal path and
//! block hash, normalized memory hash, normalized task title; never database ids).
//! With the Markdown journals, an export is enough to rebuild the memory in a fresh
//! brain without ever calling the model.
//!
//! Format (one JSON object per line, version 2):
//!   {"format":"second-brain-memory","version":2}
//!   {"t":"extraction","path":"journal/2026-12-01.md","hash":"…","model":"claude/haiku","created_at":"…","items":[…]}
//!   {"t":"correction","path":…,"hash":…,"norm_hash":"<corrected original>","content":"…","at":"…"}
//!   {"t":"retraction","path":…,"hash":…,"norm_hash":"…"}
//!   {"t":"task","path"?:…,"hash"?:…,"norm":…,"title":…,"kind":…,"status":…,"priority":…,"due":…,
//!    "estimate_min":…,"estimate_source":…,"notes":…,"completed_at":…,"origin":…,"project"?:…}
//!
//! Extractions come first, then the user's corrections, retractions and task states
//! (applied in file order). Version 1 files (extractions only) still import.
//!
//! [`import`] does the whole rebuild once the journals were scanned (`ingest` with no
//! model): it attaches the extractions to the pending blocks, replays them with no
//! model call, then applies the user's overlays. Lines that match nothing (text changed
//! or file missing) are counted, never fatal. Reprocessing retracts and re-extracts the
//! same memory, so a retraction is only exported when nothing replaced it.
//!
//! Not covered: work sessions, links drawn by the connection agent, Google ids.

use crate::brain::Brain;
use crate::db::{DocKind, fts_delete, fts_upsert};
use crate::util::{normalize, sha256_hex, ts};
use anyhow::{Context, Result, bail};
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Write};

pub const FORMAT: &str = "second-brain-memory";
pub const VERSION: u64 = 2;

/// Write every stored extraction of blocks still present in a journal, then the user's
/// corrections, retractions and tasks. Returns the number of extractions.
pub fn export(brain: &Brain, out: &mut impl Write) -> Result<usize> {
    writeln!(out, "{}", json!({ "format": FORMAT, "version": VERSION }))?;
    let mut st = brain.conn.prepare(
        "SELECT s.path, b.hash, x.model, x.created_at, x.items FROM block_extractions x
         JOIN blocks b ON b.id=x.block_id JOIN sources s ON s.id=b.source_id
         WHERE b.present=1 ORDER BY s.path, b.line",
    )?;
    let mut rows = st.query([])?;
    let mut n = 0;
    while let Some(r) = rows.next()? {
        let items: Value = serde_json::from_str(&r.get::<_, String>(4)?)?;
        let line = json!({
            "t": "extraction",
            "path": r.get::<_, String>(0)?,
            "hash": r.get::<_, String>(1)?,
            "model": r.get::<_, String>(2)?,
            "created_at": r.get::<_, String>(3)?,
            "items": items,
        });
        writeln!(out, "{line}")?;
        n += 1;
    }
    drop(rows);
    drop(st);

    // Corrections: a user memory that replaced another one of the same (present) block.
    let mut st = brain.conn.prepare(
        "SELECT s.path, b.hash, o.norm_hash, m.content, m.recorded_at FROM memories m
         JOIN memories o ON o.superseded_by=m.id
         JOIN blocks b ON b.id=m.block_id JOIN sources s ON s.id=b.source_id
         WHERE m.origin='user' AND b.present=1 ORDER BY m.id",
    )?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        let line = json!({
            "t": "correction",
            "path": r.get::<_, String>(0)?,
            "hash": r.get::<_, String>(1)?,
            "norm_hash": r.get::<_, String>(2)?,
            "content": r.get::<_, String>(3)?,
            "at": r.get::<_, String>(4)?,
        });
        writeln!(out, "{line}")?;
    }
    drop(rows);
    drop(st);

    // Retractions, unless the same memory lives on in the block (reprocess retracts and
    // re-extracts it) or the row is only an undone correction.
    let mut st = brain.conn.prepare(
        "SELECT DISTINCT s.path, b.hash, m.norm_hash FROM memories m
         JOIN blocks b ON b.id=m.block_id JOIN sources s ON s.id=b.source_id
         WHERE m.status='retracted' AND b.present=1
           AND NOT EXISTS (SELECT 1 FROM memories k WHERE k.block_id=m.block_id AND k.norm_hash=m.norm_hash
                           AND k.status IN ('active','superseded'))
           AND NOT (m.origin='user' AND NOT EXISTS (SELECT 1 FROM memories o WHERE o.superseded_by=m.id))
         ORDER BY s.path, b.line, m.norm_hash",
    )?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        let line = json!({
            "t": "retraction",
            "path": r.get::<_, String>(0)?,
            "hash": r.get::<_, String>(1)?,
            "norm_hash": r.get::<_, String>(2)?,
        });
        writeln!(out, "{line}")?;
    }
    drop(rows);
    drop(st);

    let mut st = brain.conn.prepare(
        "SELECT s.path, b.hash, t.norm, t.title, t.kind, t.status, t.priority, t.due, t.estimate_min,
                t.estimate_source, t.notes, t.completed_at, t.origin, p.name
         FROM tasks t LEFT JOIN blocks b ON b.id=t.block_id AND b.present=1
         LEFT JOIN sources s ON s.id=b.source_id LEFT JOIN entities p ON p.id=t.project_id
         ORDER BY t.id",
    )?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        let mut line = json!({
            "t": "task",
            "norm": r.get::<_, String>(2)?,
            "title": r.get::<_, String>(3)?,
            "kind": r.get::<_, String>(4)?,
            "status": r.get::<_, String>(5)?,
            "priority": r.get::<_, i64>(6)?,
            "due": r.get::<_, Option<String>>(7)?,
            "estimate_min": r.get::<_, Option<i64>>(8)?,
            "estimate_source": r.get::<_, Option<String>>(9)?,
            "notes": r.get::<_, Option<String>>(10)?,
            "completed_at": r.get::<_, Option<String>>(11)?,
            "origin": r.get::<_, String>(12)?,
        });
        if let (Some(path), Some(hash)) = (r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?) {
            line["path"] = path.into();
            line["hash"] = hash.into();
        }
        if let Some(p) = r.get::<_, Option<String>>(13)? {
            line["project"] = p.into();
        }
        writeln!(out, "{line}")?;
    }
    Ok(n)
}

#[derive(Debug, Default, PartialEq)]
pub struct ImportReport {
    /// Extractions attached to a block waiting for analysis.
    pub imported: usize,
    /// Already there (extraction, correction, retraction): left as is.
    pub skipped: usize,
    /// Extraction for a block that is no longer in the journals (text changed or file missing).
    pub unmatched: usize,
    /// Blocks filled from an extraction by the replay (no model call).
    pub replayed: usize,
    pub corrections: usize,
    pub retractions: usize,
    pub tasks_updated: usize,
    pub tasks_added: usize,
    /// Corrections, retractions and block tasks that matched nothing.
    pub overlay_unmatched: usize,
}

fn text<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v[k].as_str()
}

/// Rebuild memory from an export. Run after the journals were scanned with no model
/// (`ingest` with `llm_extraction` off). Attaches the extractions to pending blocks
/// (never overwriting anything), replays them with no model call, then applies the
/// user's corrections, retractions and task states in file order.
pub fn import(brain: &Brain, input: impl BufRead) -> Result<ImportReport> {
    // Read and check the whole file first: a bad line changes nothing.
    let mut lines: Vec<(usize, Value)> = vec![];
    let mut header = true;
    for (i, line) in input.lines().enumerate() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let v: Value = serde_json::from_str(&line).with_context(|| format!("line {}", i + 1))?;
        if std::mem::take(&mut header) {
            if v["format"] != FORMAT || !matches!(v["version"].as_u64(), Some(1 | 2)) {
                bail!("not a {FORMAT} v1 or v2 export");
            }
            continue;
        }
        match v["t"].as_str() {
            Some("extraction") => {
                let (Some(_), Some(_), Some(items)) = (text(&v, "path"), text(&v, "hash"), v["items"].as_array())
                else {
                    bail!("line {}: malformed extraction", i + 1);
                };
                if !items.iter().all(|it| it["t"].is_string()) {
                    bail!("line {}: every item needs a \"t\" type", i + 1);
                }
            }
            Some("correction") => {
                if ["path", "hash", "norm_hash", "content"].iter().any(|k| text(&v, k).is_none()) {
                    bail!("line {}: malformed correction", i + 1);
                }
            }
            Some("retraction") => {
                if ["path", "hash", "norm_hash"].iter().any(|k| text(&v, k).is_none()) {
                    bail!("line {}: malformed retraction", i + 1);
                }
            }
            Some("task") => {
                if ["norm", "title"].iter().any(|k| text(&v, k).is_none()) {
                    bail!("line {}: malformed task", i + 1);
                }
            }
            _ => continue, // unknown line type: written by a newer version
        }
        lines.push((i + 1, v));
    }

    let mut rep = ImportReport::default();
    attach_extractions(brain, &lines, &mut rep)?;
    rep.replayed = crate::ingest::replay(brain)?;
    let mut block_norms: HashMap<(String, String), HashSet<String>> = HashMap::new();
    for (_, v) in lines.iter().filter(|(_, v)| v["t"] == "task") {
        if let (Some(p), Some(h), Some(n)) = (text(v, "path"), text(v, "hash"), text(v, "norm")) {
            block_norms.entry((p.to_string(), h.to_string())).or_default().insert(n.to_string());
        }
    }
    let tx = brain.conn.unchecked_transaction()?;
    for (_, v) in &lines {
        match v["t"].as_str() {
            Some("correction") => correction(&tx, v, &mut rep)?,
            Some("retraction") => retraction(&tx, v, &mut rep)?,
            Some("task") => task(&tx, v, &block_norms, &mut rep)?,
            _ => {}
        }
    }
    tx.commit()?;
    crate::tasks::assign_default_project(brain)?;
    crate::notes::regenerate_dirty(brain)?;
    Ok(rep)
}

fn attach_extractions(brain: &Brain, lines: &[(usize, Value)], rep: &mut ImportReport) -> Result<()> {
    let tx = brain.conn.unchecked_transaction()?;
    for (_, v) in lines.iter().filter(|(_, v)| v["t"] == "extraction") {
        let (path, hash, items) = (v["path"].as_str().unwrap_or(""), v["hash"].as_str().unwrap_or(""), &v["items"]);
        let block: Option<(i64, String)> = tx
            .query_row(
                "SELECT b.id, b.status FROM blocks b JOIN sources s ON s.id=b.source_id
                 WHERE s.path=?1 AND b.hash=?2 AND b.present=1",
                params![path, hash],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((id, status)) = block else {
            rep.unmatched += 1;
            continue;
        };
        let has: bool =
            tx.query_row("SELECT EXISTS(SELECT 1 FROM block_extractions WHERE block_id=?1)", [id], |r| r.get(0))?;
        if has || status != "pending" {
            rep.skipped += 1;
            continue;
        }
        tx.execute(
            "INSERT INTO block_extractions(block_id, items, model, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![
                id,
                serde_json::to_string(items)?,
                v["model"].as_str().unwrap_or("unknown"),
                v["created_at"].as_str().unwrap_or("")
            ],
        )?;
        rep.imported += 1;
    }
    tx.commit()?;
    Ok(())
}

/// The memory of block (path, hash) with this normalized hash, in the given statuses.
fn find_memory(conn: &Connection, path: &str, hash: &str, norm_hash: &str, statuses: &str) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT m.id FROM memories m JOIN blocks b ON b.id=m.block_id JOIN sources s ON s.id=b.source_id
                 WHERE s.path=?1 AND b.hash=?2 AND m.norm_hash=?3 AND m.status IN ({statuses}) ORDER BY m.id LIMIT 1"
            ),
            params![path, hash, norm_hash],
            |r| r.get(0),
        )
        .optional()?)
}

fn correction(conn: &Connection, v: &Value, rep: &mut ImportReport) -> Result<()> {
    let (path, hash, orig, content) = (
        v["path"].as_str().unwrap_or(""),
        v["hash"].as_str().unwrap_or(""),
        v["norm_hash"].as_str().unwrap_or(""),
        v["content"].as_str().unwrap_or("").trim(),
    );
    // Same correction already applied (a second import).
    let kind: Option<String> = conn
        .query_row(
            "SELECT m.kind FROM memories m JOIN blocks b ON b.id=m.block_id JOIN sources s ON s.id=b.source_id
             WHERE s.path=?1 AND b.hash=?2 AND m.norm_hash=?3 LIMIT 1",
            params![path, hash, orig],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(kind) = kind {
        let already = sha256_hex(&format!("{kind}:{}", normalize(content)));
        if find_memory(conn, path, hash, &already, "'active','superseded'")?.is_some_and(|id| {
            conn.query_row("SELECT origin='user' FROM memories WHERE id=?1", [id], |r| r.get(0)).unwrap_or(false)
        }) {
            rep.skipped += 1;
            return Ok(());
        }
    }
    match find_memory(conn, path, hash, orig, "'active'")? {
        Some(id) if !content.is_empty() => {
            crate::memory::supersede_with(conn, id, content, v["at"].as_str())?;
            rep.corrections += 1;
        }
        _ => rep.overlay_unmatched += 1,
    }
    Ok(())
}

fn retraction(conn: &Connection, v: &Value, rep: &mut ImportReport) -> Result<()> {
    let (path, hash, norm) =
        (v["path"].as_str().unwrap_or(""), v["hash"].as_str().unwrap_or(""), v["norm_hash"].as_str().unwrap_or(""));
    if let Some(id) = find_memory(conn, path, hash, norm, "'active'")? {
        conn.execute("UPDATE memories SET status='retracted' WHERE id=?1", [id])?;
        fts_delete(conn, DocKind::Memory, id)?;
        conn.execute(
            "UPDATE entities SET dirty=1 WHERE id IN (SELECT entity_id FROM memory_entities WHERE memory_id=?1)",
            [id],
        )?;
        crate::db::kv_set(conn, "profile_dirty", "1")?;
        rep.retractions += 1;
    } else if find_memory(conn, path, hash, norm, "'retracted'")?.is_some() {
        rep.skipped += 1;
    } else {
        rep.overlay_unmatched += 1;
    }
    Ok(())
}

/// Task of block (path, hash) standing in for the exported `norm` that no task carries.
fn renamed(
    conn: &Connection,
    path: &str,
    hash: &str,
    norm: &str,
    block_norms: &HashMap<(String, String), HashSet<String>>,
) -> Result<Option<i64>> {
    let Some(named) = block_norms.get(&(path.to_string(), hash.to_string())) else { return Ok(None) };
    let mut st = conn.prepare(
        "SELECT t.id, t.norm FROM tasks t JOIN blocks b ON b.id=t.block_id JOIN sources s ON s.id=b.source_id
         WHERE s.path=?1 AND b.hash=?2 ORDER BY t.id",
    )?;
    let tasks: Vec<(i64, String)> =
        st.query_map(params![path, hash], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let free: Vec<i64> = tasks.iter().filter(|(_, n)| !named.contains(n)).map(|(id, _)| *id).collect();
    let lines_without_task = named.iter().filter(|n| !tasks.iter().any(|(_, t)| t == *n)).count();
    Ok(match (free.as_slice(), lines_without_task, tasks.iter().any(|(_, n)| n == norm)) {
        ([id], 1, false) => Some(*id),
        _ => None,
    })
}

fn task(
    conn: &Connection,
    v: &Value,
    block_norms: &HashMap<(String, String), HashSet<String>>,
    rep: &mut ImportReport,
) -> Result<()> {
    let norm = v["norm"].as_str().unwrap_or("");
    let s = |k: &str| v[k].as_str().map(str::to_string);
    let (status, due, est, est_src, notes, done) = (
        s("status").unwrap_or_else(|| "open".into()),
        s("due"),
        v["estimate_min"].as_i64(),
        s("estimate_source"),
        s("notes"),
        s("completed_at"),
    );
    let priority = v["priority"].as_i64().unwrap_or(3).clamp(1, 4);
    let now = ts(Utc::now());
    if let (Some(path), Some(hash)) = (v["path"].as_str(), v["hash"].as_str()) {
        let id: Option<i64> = conn
            .query_row(
                "SELECT t.id FROM tasks t JOIN blocks b ON b.id=t.block_id JOIN sources s ON s.id=b.source_id
                 WHERE s.path=?1 AND b.hash=?2 AND t.norm=?3 ORDER BY t.id LIMIT 1",
                params![path, hash, norm],
                |r| r.get(0),
            )
            .optional()?;
        // A task the user renamed no longer matches by title: when the block has exactly one
        // task no line of the export names, and exactly one line names no task, they are the same.
        let (id, was_renamed) = match id {
            Some(id) => (Some(id), false),
            None => {
                let r = renamed(conn, path, hash, norm, block_norms)?;
                (r, r.is_some())
            }
        };
        let Some(id) = id else {
            rep.overlay_unmatched += 1;
            return Ok(());
        };
        if was_renamed {
            // The user's title wins: same task, new name.
            let title = v["title"].as_str().unwrap_or("");
            conn.execute("UPDATE tasks SET title=?2, norm=?3 WHERE id=?1", params![id, title, norm])?;
            fts_upsert(conn, DocKind::Task, id, title, "task")?;
        }
        let n = conn.execute(
            "UPDATE tasks SET status=?2, priority=?3, due=?4, estimate_min=?5, estimate_source=?6, notes=?7,
               completed_at=?8, updated_at=?9
             WHERE id=?1 AND (status IS NOT ?2 OR priority IS NOT ?3 OR due IS NOT ?4 OR estimate_min IS NOT ?5
               OR estimate_source IS NOT ?6 OR notes IS NOT ?7 OR completed_at IS NOT ?8)",
            params![id, status, priority, due, est, est_src, notes, done, now],
        )?;
        if n > 0 {
            rep.tasks_updated += 1;
        }
        return Ok(());
    }
    let exists: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM tasks WHERE norm=?1)", [norm], |r| r.get(0))?;
    if exists {
        rep.skipped += 1;
        return Ok(());
    }
    let title = v["title"].as_str().unwrap_or("");
    let project = match v["project"].as_str() {
        Some(name) => Some(crate::memory::ensure_entity(conn, "project", name, &mut Default::default())?),
        None => None,
    };
    conn.execute(
        "INSERT INTO tasks(kind, title, norm, project_id, status, priority, due, estimate_min, estimate_source,
           notes, block_id, origin, created_at, updated_at, completed_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,NULL,?11,?12,?12,?13)",
        params![
            s("kind").filter(|k| k == "deadline").unwrap_or_else(|| "task".into()),
            title,
            norm,
            project,
            status,
            priority,
            due,
            est,
            est_src,
            notes,
            s("origin").unwrap_or_else(|| "user".into()),
            now,
            done
        ],
    )?;
    fts_upsert(conn, DocKind::Task, conn.last_insert_rowid(), title, "task")?;
    rep.tasks_added += 1;
    Ok(())
}
