//! Portable memory: what the model extracted from each journal block, as JSON
//! Lines keyed by (journal path, block hash). With the Markdown journals, an
//! export is enough to rebuild the memory in a fresh brain without calling the
//! model: `import`, then `ingest` replays the stored extractions.
//!
//! Format (one JSON object per line):
//!   {"format":"second-brain-memory","version":1}
//!   {"t":"extraction","path":"journal/2026-12-01.md","hash":"…","model":"claude/haiku","created_at":"…","items":[…]}
//!
//! Not covered yet: edits made outside the journal (retractions, task states).

use crate::brain::Brain;
use anyhow::{Context, Result, bail};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::io::{BufRead, Write};

pub const FORMAT: &str = "second-brain-memory";
pub const VERSION: u64 = 1;

/// Write every stored extraction of blocks still present in a journal. Returns the count.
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
    Ok(n)
}

#[derive(Debug, Default, PartialEq)]
pub struct ImportReport {
    /// Extractions attached to a block waiting for analysis.
    pub imported: usize,
    /// The block already has an extraction or was already analysed: left as is.
    pub skipped: usize,
    /// No such block in the journals (text changed or file missing).
    pub unmatched: usize,
}

/// Attach exported extractions to the matching journal blocks. Run after the
/// journals were scanned (`ingest` with no model) and before the next `ingest`,
/// which then applies them with no model call. Never overwrites anything.
pub fn import(brain: &Brain, input: impl BufRead) -> Result<ImportReport> {
    let mut rep = ImportReport::default();
    let tx = brain.conn.unchecked_transaction()?;
    let mut header = true;
    for (i, line) in input.lines().enumerate() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let v: Value = serde_json::from_str(&line).with_context(|| format!("line {}", i + 1))?;
        if std::mem::take(&mut header) {
            if v["format"] != FORMAT || v["version"].as_u64() != Some(VERSION) {
                bail!("not a {FORMAT} v{VERSION} export");
            }
            continue;
        }
        if v["t"] != "extraction" {
            continue;
        }
        let (Some(path), Some(hash), Some(items)) = (v["path"].as_str(), v["hash"].as_str(), v["items"].as_array())
        else {
            bail!("line {}: malformed extraction", i + 1);
        };
        if !items.iter().all(|it| it["t"].is_string()) {
            bail!("line {}: every item needs a \"t\" type", i + 1);
        }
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
    Ok(rep)
}
