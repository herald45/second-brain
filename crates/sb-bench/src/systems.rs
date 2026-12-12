//! Retrieval systems under test. Each one indexes a corpus, then ranks evidence
//! units (turns or sessions) for a question. Higher score = more relevant.

use crate::dataset::{Corpus, Query, Session};
use anyhow::Result;
use rusqlite::Connection;
use sb_core::util::est_tokens;
use std::collections::HashMap;

/// How many units a system may return per question.
pub const DEPTH: usize = 500;

#[derive(Debug, Clone)]
pub struct Unit {
    pub session: String,
    /// `None` when the unit is a whole session.
    pub turn: Option<String>,
    pub score: f64,
    /// Estimated tokens this unit would cost in a prompt.
    pub tokens: usize,
}

pub trait System {
    fn name(&self) -> String;
    fn index(&mut self, corpus: &Corpus) -> Result<()>;
    fn rank(&self, q: &Query) -> Result<Vec<Unit>>;
    /// Whether `score` is meaningful for abstention (a pure ordering is not).
    fn scored(&self) -> bool {
        true
    }
}

pub fn render_turn(speaker: &str, text: &str) -> String {
    format!("{speaker}: {text}")
}

pub fn session_text(s: &Session) -> String {
    s.turns.iter().map(|t| render_turn(&t.speaker, &t.text)).collect::<Vec<_>>().join("\n")
}

// ---------- BM25 on raw text, no extraction ----------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Granularity {
    Turn,
    Session,
}

/// BM25 over the raw conversation in an in-memory FTS5 table. The query is
/// built exactly like the engine's own (`retrieval::fts_query`), so only the
/// tokenizer and the granularity differ from the existing search.
pub struct Bm25 {
    label: &'static str,
    tokenizer: &'static str,
    gran: Granularity,
    conn: Connection,
    units: Vec<(String, Option<String>, usize)>,
}

impl Bm25 {
    pub fn new(label: &'static str, tokenizer: &'static str, gran: Granularity) -> Result<Bm25> {
        Ok(Bm25 { label, tokenizer, gran, conn: Connection::open_in_memory()?, units: vec![] })
    }
}

impl System for Bm25 {
    fn name(&self) -> String {
        self.label.to_string()
    }

    fn index(&mut self, corpus: &Corpus) -> Result<()> {
        self.conn = Connection::open_in_memory()?;
        self.conn.execute_batch(&format!("CREATE VIRTUAL TABLE d USING fts5(body, tokenize='{}');", self.tokenizer))?;
        self.units.clear();
        let tx = self.conn.transaction()?;
        {
            let mut ins = tx.prepare("INSERT INTO d(rowid, body) VALUES (?1, ?2)")?;
            for s in &corpus.sessions {
                match self.gran {
                    Granularity::Session => {
                        let text = session_text(s);
                        ins.execute(rusqlite::params![self.units.len() as i64, text])?;
                        self.units.push((s.id.clone(), None, est_tokens(&text)));
                    }
                    Granularity::Turn => {
                        for t in &s.turns {
                            let text = render_turn(&t.speaker, &t.text);
                            ins.execute(rusqlite::params![self.units.len() as i64, text])?;
                            self.units.push((s.id.clone(), Some(t.id.clone()), est_tokens(&text)));
                        }
                    }
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    fn rank(&self, q: &Query) -> Result<Vec<Unit>> {
        let fq = sb_core::retrieval::fts_query(&q.question);
        if fq.is_empty() {
            return Ok(vec![]);
        }
        let mut st =
            self.conn.prepare("SELECT rowid, bm25(d) FROM d WHERE d MATCH ?1 ORDER BY bm25(d), rowid LIMIT ?2")?;
        let rows: Vec<(i64, f64)> = st
            .query_map(rusqlite::params![fq, DEPTH as i64], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows
            .into_iter()
            .map(|(i, s)| {
                let (session, turn, tokens) = self.units[i as usize].clone();
                Unit { session, turn, score: -s, tokens }
            })
            .collect())
    }
}

// ---------- the engine as it ships ----------

/// The real pipeline: each session is a dated journal file, ingested by
/// `sb_core::ingest` without a model (blocks only), then searched with
/// `sb_core::retrieval::search` over memories and journal blocks.
pub struct Existing {
    dir: Option<tempfile::TempDir>,
    brain: Option<sb_core::Brain>,
    /// file stem -> (start line of each turn, session id, turn id, tokens), sorted by line
    lines: HashMap<String, Vec<(usize, String, String, usize)>>,
}

impl Existing {
    pub fn new() -> Existing {
        Existing { dir: None, brain: None, lines: HashMap::new() }
    }
}

impl System for Existing {
    fn name(&self) -> String {
        "existing".into()
    }

    fn index(&mut self, corpus: &Corpus) -> Result<()> {
        self.brain = None;
        let dir = tempfile::tempdir()?;
        sb_core::Brain::init(dir.path())?;
        let cfg = sb_core::config::Config { timezone: "UTC".into(), ..Default::default() };
        let now = chrono::DateTime::parse_from_rfc3339("2030-01-01T00:00:00Z")?.with_timezone(&chrono::Utc);
        let brain = sb_core::Brain::open_with(dir.path(), cfg, sb_core::inference::Provider::None, now)?;
        self.lines.clear();
        for (i, s) in corpus.sessions.iter().enumerate() {
            // Neutral file names: the path is indexed as the FTS title (weight 3).
            let stem = format!("s{i:04}");
            let mut text = String::from("---\n");
            if let Some(d) = s.date {
                text.push_str(&format!("date: {d}\n"));
            }
            text.push_str("---\n\n");
            let mut map = vec![];
            for t in &s.turns {
                let line = text.lines().count() + 1;
                let body = render_turn(&t.speaker, &t.text);
                map.push((line, s.id.clone(), t.id.clone(), est_tokens(&body)));
                // Turns stay separate blocks; inner blank lines would split them further.
                text.push_str(body.trim());
                text.push_str("\n\n");
            }
            std::fs::write(brain.vault().join(format!("journal/{stem}.md")), text)?;
            self.lines.insert(stem, map);
        }
        sb_core::ingest::ingest_all(&brain)?;
        self.brain = Some(brain);
        self.dir = Some(dir);
        Ok(())
    }

    fn rank(&self, q: &Query) -> Result<Vec<Unit>> {
        let brain = self.brain.as_ref().expect("indexed");
        let hits = sb_core::retrieval::search(brain, &q.question, DEPTH, Some(&["memory", "journal"]))?;
        let mut out = vec![];
        for h in hits {
            let Some(src) = h.source else { continue };
            let Some((path, line)) = src.rsplit_once(':') else { continue };
            let stem = std::path::Path::new(path).file_stem().and_then(|s| s.to_str()).unwrap_or("");
            let (Some(map), Ok(line)) = (self.lines.get(stem), line.parse::<usize>()) else { continue };
            // The turn that starts at or before this block's line.
            let Some(t) = map.iter().rev().find(|(l, ..)| *l <= line) else { continue };
            out.push(Unit {
                session: t.1.clone(),
                turn: Some(t.2.clone()),
                score: -h.score,
                tokens: est_tokens(&h.body),
            });
        }
        Ok(out)
    }
}

// ---------- no retrieval: most recent first / everything ----------

/// Sessions from the most recent to the oldest. Its prefix at depth k is what a
/// "last k sessions in context" memory sees; at full depth it is full context.
pub struct Recency {
    order: Vec<Unit>,
}

impl Recency {
    pub fn new() -> Recency {
        Recency { order: vec![] }
    }
}

impl System for Recency {
    fn name(&self) -> String {
        "recency".into()
    }
    fn scored(&self) -> bool {
        false
    }
    fn index(&mut self, corpus: &Corpus) -> Result<()> {
        let mut idx: Vec<usize> = (0..corpus.sessions.len()).collect();
        // Stable: undated sessions keep corpus order, newest first.
        idx.sort_by(|&a, &b| corpus.sessions[b].date.cmp(&corpus.sessions[a].date).then(b.cmp(&a)));
        self.order = idx
            .into_iter()
            .map(|i| {
                let s = &corpus.sessions[i];
                Unit { session: s.id.clone(), turn: None, score: 0.0, tokens: est_tokens(&session_text(s)) }
            })
            .collect();
        Ok(())
    }
    fn rank(&self, _q: &Query) -> Result<Vec<Unit>> {
        Ok(self.order.clone())
    }
}

// ---------- experimental: reciprocal rank fusion ----------

/// Reciprocal rank fusion of several systems (k = 60), at turn level when the
/// members return turns. Experimental: kept only if it beats its best member.
pub struct Fusion {
    label: String,
    members: Vec<Box<dyn System>>,
}

impl Fusion {
    pub fn new(label: &str, members: Vec<Box<dyn System>>) -> Fusion {
        Fusion { label: label.into(), members }
    }
}

impl System for Fusion {
    fn name(&self) -> String {
        self.label.clone()
    }
    fn index(&mut self, corpus: &Corpus) -> Result<()> {
        for m in &mut self.members {
            m.index(corpus)?;
        }
        Ok(())
    }
    fn rank(&self, q: &Query) -> Result<Vec<Unit>> {
        let mut acc: Vec<Unit> = vec![];
        let mut pos: HashMap<(String, Option<String>), usize> = HashMap::new();
        for m in &self.members {
            for (r, u) in m.rank(q)?.into_iter().enumerate() {
                let add = 1.0 / (60.0 + r as f64 + 1.0);
                let key = (u.session.clone(), u.turn.clone());
                match pos.get(&key) {
                    Some(&i) => acc[i].score += add,
                    None => {
                        pos.insert(key, acc.len());
                        acc.push(Unit { score: add, ..u });
                    }
                }
            }
        }
        // Ties keep first-seen order: deterministic.
        acc.sort_by(|a, b| b.score.total_cmp(&a.score));
        acc.truncate(DEPTH);
        Ok(acc)
    }
}

// ---------- everything when it fits, search otherwise ----------

/// When the whole memory fits in `budget` tokens, return all of it (newest
/// first); otherwise defer to `inner`. The simplest answer for a small memory.
pub struct FitOrSearch {
    budget: usize,
    all: Recency,
    total: usize,
    inner: Box<dyn System>,
}

impl System for FitOrSearch {
    fn name(&self) -> String {
        format!("fit{}k-{}", self.budget / 1000, self.inner.name())
    }
    fn index(&mut self, corpus: &Corpus) -> Result<()> {
        self.total = corpus.sessions.iter().map(|s| est_tokens(&session_text(s))).sum();
        self.all.index(corpus)?;
        self.inner.index(corpus)
    }
    fn rank(&self, q: &Query) -> Result<Vec<Unit>> {
        if self.total <= self.budget { self.all.rank(q) } else { self.inner.rank(q) }
    }
    fn scored(&self) -> bool {
        false
    }
}

/// Every system known to the harness, by name.
pub fn build(name: &str) -> Result<Box<dyn System>> {
    use Granularity::*;
    Ok(match name {
        "existing" => Box::new(Existing::new()),
        "recency" => Box::new(Recency::new()),
        "bm25-turn" => Box::new(Bm25::new("bm25-turn", "porter unicode61", Turn)?),
        "bm25-session" => Box::new(Bm25::new("bm25-session", "porter unicode61", Session)?),
        "bm25-turn-nostem" => Box::new(Bm25::new("bm25-turn-nostem", "unicode61 remove_diacritics 2", Turn)?),
        "bm25-turn-trigram" => Box::new(Bm25::new("bm25-turn-trigram", "trigram", Turn)?),
        "hybrid" => Box::new(Fusion::new(
            "hybrid",
            vec![
                Box::new(Bm25::new("a", "porter unicode61", Turn)?),
                Box::new(Bm25::new("b", "unicode61 remove_diacritics 2", Turn)?),
                Box::new(Bm25::new("c", "porter unicode61", Session)?),
            ],
        )),
        "fit4k-existing" => {
            Box::new(FitOrSearch { budget: 4000, all: Recency::new(), total: 0, inner: Box::new(Existing::new()) })
        }
        other => anyhow::bail!("unknown system {other}"),
    })
}

pub const ALL: &[&str] = &[
    "existing",
    "fit4k-existing",
    "bm25-turn",
    "bm25-session",
    "bm25-turn-nostem",
    "bm25-turn-trigram",
    "hybrid",
    "recency",
];
