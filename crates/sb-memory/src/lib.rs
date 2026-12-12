//! # sb-memory
//!
//! A local-first personal memory engine. Notes go in as dated Markdown files;
//! questions get back dated evidence with its source (`file:line`), ready for any
//! model. Everything lives in one directory: the Markdown files (the truth) and
//! one SQLite file (an index you can rebuild).
//!
//! The model proposes, the engine validates: an [`Extractor`] turns new
//! paragraphs into typed memories (JSON), which are checked before one
//! transaction writes them. Without an extractor, notes are still stored,
//! searchable and given as evidence; they simply wait for extraction.
//!
//! ```no_run
//! use sb_memory::Memory;
//! # fn main() -> anyhow::Result<()> {
//! let mut mem = Memory::open("my-memory".as_ref(), None)?;
//! mem.write(chrono::NaiveDate::from_ymd_opt(2027, 1, 1).unwrap(), "Moved to Lyon today.")?;
//! mem.ingest()?;
//! let ctx = mem.context("Where do I live?")?;
//! println!("{}", ctx.text); // hand this to your model, with the question
//! # Ok(()) }
//! ```
//!
//! This crate is the stable surface of the engine. It wraps `sb-core`, which
//! also carries the Second Brain application's tasks and planning; only the
//! memory operations below are part of this API.

use anyhow::Result;
use chrono::NaiveDate;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

pub use sb_core::forget::Selector;
pub use sb_core::memory::Version;
pub use sb_core::retrieval::Context;

/// System prompt for answering from a [`Context`]: answer only from the notes,
/// say when they are insufficient, the most recent note wins. Measured with
/// `sb-bench --answers`.
pub use sb_core::retrieval::ASK_SYSTEM as ANSWER_INSTRUCTIONS;

/// Turns text into the engine's JSON. `system` and `prompt` are the
/// extraction instructions and the new paragraphs; return the model's raw
/// text. Any model fits: a hosted API, a local model, rules.
pub trait Extractor: Send + Sync + 'static {
    fn complete(&self, system: &str, prompt: &str) -> Result<String>;
}

impl<F> Extractor for F
where
    F: Fn(&str, &str) -> Result<String> + Send + Sync + 'static,
{
    fn complete(&self, system: &str, prompt: &str) -> Result<String> {
        self(system, prompt)
    }
}

/// A search result.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    /// `memory` (an extracted fact) or `journal` (a paragraph of a note).
    pub kind: String,
    /// The memory id, for `history`, `correct`, `retract` and `forget`.
    pub id: i64,
    pub text: String,
    /// YYYY-MM-DD: when it happened or was written.
    pub date: Option<String>,
    /// `journal/2027-01-01.md:3`
    pub source: Option<String>,
}

/// What an ingest did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ingested {
    pub files_changed: usize,
    pub new_paragraphs: usize,
    pub new_memories: usize,
    pub model_calls: usize,
    /// Paragraphs waiting for extraction (no extractor, budget, or failure).
    pub pending: usize,
    pub warnings: Vec<String>,
}

pub use sb_core::forget::Report as Forgotten;
pub use sb_core::portable::ImportReport as Imported;

pub struct Memory {
    brain: sb_core::Brain,
}

impl Memory {
    /// Open the memory in `home`, creating it if needed. Settings come from
    /// `home/config.toml`; the extractor, when given, replaces its provider.
    pub fn open(home: &Path, extractor: Option<Box<dyn Extractor>>) -> Result<Memory> {
        if !home.join("data").exists() {
            sb_core::Brain::init(home)?;
        }
        let mut brain = sb_core::Brain::open(home)?;
        if let Some(x) = extractor {
            brain.provider = sb_core::inference::Provider::custom(move |req| x.complete(&req.system, &req.prompt));
        }
        Ok(Memory { brain })
    }

    /// The engine underneath, for what this API does not cover yet.
    pub fn core(&self) -> &sb_core::Brain {
        &self.brain
    }

    /// Append `text` to the note of `date` (`journal/<date>.md`), as a new paragraph.
    pub fn write(&self, date: NaiveDate, text: &str) -> Result<PathBuf> {
        let path = self.brain.vault().join(format!("journal/{date}.md"));
        let mut body = std::fs::read_to_string(&path).unwrap_or_else(|_| format!("# {date}\n"));
        if !body.ends_with('\n') {
            body.push('\n');
        }
        body.push('\n');
        body.push_str(text.trim());
        body.push('\n');
        sb_core::util::atomic_write(&path, &body)?;
        Ok(path)
    }

    /// Read every changed note: new paragraphs are stored, then extracted by
    /// the extractor (one call per batch). Unchanged files cost nothing.
    pub fn ingest(&self) -> Result<Ingested> {
        let r = sb_core::ingest::ingest_all(&self.brain)?;
        Ok(Ingested {
            files_changed: r.files_changed,
            new_paragraphs: r.new_blocks,
            new_memories: r.stats.memories_created,
            model_calls: r.llm_calls,
            pending: r.pending_left,
            warnings: r.warnings,
        })
    }

    /// Full-text search (BM25) over memories and note paragraphs.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<Hit>> {
        let hits = sb_core::retrieval::search(&self.brain, query, limit, Some(&["memory", "journal"]))?;
        Ok(hits
            .into_iter()
            .map(|h| Hit {
                kind: if h.kind == sb_core::db::DocKind::Memory { "memory" } else { "journal" }.into(),
                id: h.id,
                text: h.body,
                date: h.date,
                source: h.source,
            })
            .collect())
    }

    /// The evidence for a question: the whole memory while it is small, else
    /// the best search results, dated and sourced. No model call.
    pub fn context(&self, question: &str) -> Result<Context> {
        sb_core::retrieval::context(&self.brain, question)
    }

    /// Every version of a memory, oldest first.
    pub fn history(&self, id: i64) -> Result<Vec<Version>> {
        sb_core::memory::history(&self.brain.conn, id)
    }

    /// Replace a memory's text; the old version stays in its history. Returns the new id.
    pub fn correct(&self, id: i64, text: &str) -> Result<i64> {
        let new = sb_core::memory::correct(&self.brain, id, text)?;
        sb_core::notes::regenerate_dirty(&self.brain)?;
        Ok(new)
    }

    /// Withdraw a memory without touching the note it came from.
    pub fn retract(&self, id: i64) -> Result<()> {
        sb_core::memory::retract(&self.brain, id)?;
        sb_core::notes::regenerate_dirty(&self.brain)?;
        Ok(())
    }

    /// Erase the paragraphs `what` selects, everything derived from them, and
    /// their text in the notes; then check the bytes on disk. With `dry_run`,
    /// only report what would go. `delete_backups` also removes database
    /// backups that still hold the text.
    pub fn forget(&self, what: &Selector, dry_run: bool, delete_backups: bool) -> Result<ForgetOutcome> {
        let plan = sb_core::forget::plan(&self.brain, what)?;
        if dry_run {
            return Ok(ForgetOutcome::Planned(plan));
        }
        Ok(ForgetOutcome::Done(sb_core::forget::run(&self.brain, &plan, delete_backups)?))
    }

    /// Write the memory as JSON Lines: what the model extracted from each
    /// paragraph, plus corrections, retractions and task states. With the
    /// notes, this rebuilds the memory without any model call.
    pub fn export(&self, out: &mut impl Write) -> Result<usize> {
        sb_core::portable::export(&self.brain, out)
    }

    /// Rebuild from an export and the notes already in `home/vault/journal`.
    /// Never calls the model and never overwrites what is already there.
    pub fn import(&mut self, input: impl BufRead) -> Result<Imported> {
        let before = self.brain.cfg.ingest.llm_extraction;
        self.brain.cfg.ingest.llm_extraction = false;
        let scanned = sb_core::ingest::ingest_all(&self.brain);
        let result = scanned.and_then(|_| sb_core::portable::import(&self.brain, input));
        self.brain.cfg.ingest.llm_extraction = before;
        result
    }
}

pub enum ForgetOutcome {
    Planned(sb_core::forget::Plan),
    Done(Forgotten),
}
