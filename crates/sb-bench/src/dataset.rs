//! Datasets in one shape: corpora of dated sessions made of turns, and questions
//! that point at the sessions and turns holding their evidence.

use anyhow::{Context, Result, bail};
use chrono::NaiveDate;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Debug, Clone, Deserialize)]
pub struct Turn {
    pub id: String,
    pub speaker: String,
    pub text: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Session {
    pub id: String,
    pub date: Option<NaiveDate>,
    pub turns: Vec<Turn>,
}

#[derive(Debug, Clone)]
pub struct Corpus {
    pub sessions: Vec<Session>,
}

#[derive(Debug, Clone)]
pub struct Query {
    pub id: String,
    /// Index into `Dataset::corpora`.
    pub corpus: usize,
    pub category: String,
    pub question: String,
    /// When the question is asked: "today" for the answering model.
    pub date: Option<NaiveDate>,
    /// Reference answer, for judging final answers (`--answers`).
    pub answer: String,
    pub evidence_sessions: Vec<String>,
    pub evidence_turns: Vec<String>,
    /// No answer exists in the corpus: the right behaviour is to say so.
    pub abstain: bool,
}

#[derive(Debug, Clone)]
pub struct Dataset {
    pub name: String,
    pub corpora: Vec<Corpus>,
    pub queries: Vec<Query>,
}

impl Dataset {
    /// Keep the first `n` questions (and only the corpora they use).
    pub fn truncate(&mut self, n: usize) {
        self.queries.truncate(n);
        self.drop_unused_corpora();
    }

    /// Keep the first `n` questions of each category, questions without an
    /// answer counted as their own category. A fixed, reproducible sample.
    pub fn per_category(&mut self, n: usize) {
        let mut seen = std::collections::HashMap::<String, usize>::new();
        self.queries.retain(|q| {
            let key = if q.abstain { "abstention".to_string() } else { q.category.clone() };
            let c = seen.entry(key).or_default();
            *c += 1;
            *c <= n
        });
        self.drop_unused_corpora();
    }

    fn drop_unused_corpora(&mut self) {
        let used: BTreeSet<usize> = self.queries.iter().map(|q| q.corpus).collect();
        let mut remap = vec![usize::MAX; self.corpora.len()];
        let mut kept = vec![];
        for (i, c) in std::mem::take(&mut self.corpora).into_iter().enumerate() {
            if used.contains(&i) {
                remap[i] = kept.len();
                kept.push(c);
            }
        }
        self.corpora = kept;
        for q in &mut self.queries {
            q.corpus = remap[q.corpus];
        }
    }
}

// ---------- local suite (this repository) ----------

#[derive(Deserialize)]
struct LocalCorpus {
    sessions: Vec<Session>,
    queries: Vec<LocalQuery>,
}

#[derive(Deserialize)]
struct LocalQuery {
    id: String,
    category: String,
    question: String,
    date: Option<NaiveDate>,
    #[serde(default)]
    evidence_sessions: Vec<String>,
    #[serde(default)]
    evidence_turns: Vec<String>,
    #[serde(default)]
    abstain: bool,
    answer: String,
}

pub fn load_local(path: &Path) -> Result<Dataset> {
    let raw = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let local: Vec<LocalCorpus> = serde_json::from_str(&raw).context("parsing local suite")?;
    let mut ds = Dataset { name: "local".into(), corpora: vec![], queries: vec![] };
    for c in local {
        let idx = ds.corpora.len();
        let sessions: BTreeSet<&str> = c.sessions.iter().map(|s| s.id.as_str()).collect();
        let turns: BTreeSet<&str> = c.sessions.iter().flat_map(|s| s.turns.iter().map(|t| t.id.as_str())).collect();
        for q in c.queries {
            for e in &q.evidence_sessions {
                anyhow::ensure!(sessions.contains(e.as_str()), "{}: unknown evidence session {e}", q.id);
            }
            for e in &q.evidence_turns {
                anyhow::ensure!(turns.contains(e.as_str()), "{}: unknown evidence turn {e}", q.id);
            }
            anyhow::ensure!(q.abstain || !q.evidence_sessions.is_empty(), "{}: no evidence and not abstain", q.id);
            ds.queries.push(Query {
                id: q.id,
                corpus: idx,
                category: q.category,
                question: q.question,
                date: q.date,
                answer: q.answer,
                evidence_sessions: q.evidence_sessions,
                evidence_turns: q.evidence_turns,
                abstain: q.abstain,
            });
        }
        ds.corpora.push(Corpus { sessions: c.sessions });
    }
    Ok(ds)
}

// ---------- LongMemEval (Wu et al., 2024; MIT) ----------

#[derive(Deserialize)]
struct LmeTurn {
    role: String,
    content: String,
    #[serde(default)]
    has_answer: bool,
}

#[derive(Deserialize)]
struct LmeInstance {
    question_id: String,
    question_type: String,
    question: String,
    question_date: String,
    haystack_session_ids: Vec<String>,
    haystack_dates: Vec<String>,
    haystack_sessions: Vec<Vec<LmeTurn>>,
    answer_session_ids: Vec<String>,
    answer: Value,
}

/// Answers are strings or numbers in the published files.
fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// "2023/04/10 (Mon) 23:07" -> 2023-04-10
fn lme_date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.get(..10)?, "%Y/%m/%d").ok()
}

pub fn load_longmemeval(path: &Path) -> Result<Dataset> {
    let file = std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let raw: Vec<LmeInstance> =
        serde_json::from_reader(std::io::BufReader::new(file)).context("parsing LongMemEval")?;
    let mut ds = Dataset { name: "longmemeval".into(), corpora: vec![], queries: vec![] };
    for inst in raw {
        if inst.haystack_session_ids.len() != inst.haystack_sessions.len() {
            bail!("{}: session ids and sessions differ in length", inst.question_id);
        }
        let mut evidence_turns = vec![];
        let sessions = inst
            .haystack_session_ids
            .iter()
            .zip(inst.haystack_sessions)
            .enumerate()
            .map(|(i, (sid, turns))| Session {
                id: sid.clone(),
                date: inst.haystack_dates.get(i).and_then(|d| lme_date(d)),
                turns: turns
                    .into_iter()
                    .enumerate()
                    .map(|(j, t)| {
                        let id = format!("{sid}#{j}");
                        if t.has_answer {
                            evidence_turns.push(id.clone());
                        }
                        Turn { id, speaker: t.role, text: t.content }
                    })
                    .collect(),
            })
            .collect();
        let abstain = inst.question_id.ends_with("_abs");
        ds.queries.push(Query {
            id: inst.question_id.clone(),
            corpus: ds.corpora.len(),
            category: inst.question_type,
            question: inst.question,
            date: lme_date(&inst.question_date),
            answer: text_of(&inst.answer),
            evidence_sessions: if abstain { vec![] } else { inst.answer_session_ids },
            evidence_turns: if abstain { vec![] } else { evidence_turns },
            abstain,
        });
        ds.corpora.push(Corpus { sessions });
    }
    Ok(ds)
}

// ---------- LoCoMo (Maharana et al., 2024; CC BY-NC 4.0) ----------

/// Category numbers as commonly reported for LoCoMo; the dataset itself does not name them.
fn locomo_category(n: i64) -> &'static str {
    match n {
        1 => "multi-hop",
        2 => "temporal",
        3 => "open-domain",
        4 => "single-hop",
        5 => "adversarial",
        _ => "unknown",
    }
}

/// "1:56 pm on 8 May, 2023" -> 2023-05-08
fn locomo_date(s: &str) -> Option<NaiveDate> {
    let d = s.split(" on ").nth(1)?.trim();
    NaiveDate::parse_from_str(d, "%d %B, %Y").or_else(|_| NaiveDate::parse_from_str(d, "%d %b, %Y")).ok()
}

fn dia_ids(v: &Value) -> Vec<String> {
    let mut out = vec![];
    for e in v.as_array().into_iter().flatten() {
        for part in e.as_str().unwrap_or("").split([';', ',']) {
            let p = part.trim();
            if let Some((s, t)) = p.strip_prefix('D').and_then(|r| r.split_once(':'))
                && s.parse::<u32>().is_ok()
                && t.parse::<u32>().is_ok()
            {
                out.push(p.to_string());
            }
        }
    }
    out
}

pub fn load_locomo(path: &Path) -> Result<Dataset> {
    let raw: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(path)?).context("parsing LoCoMo")?;
    let mut ds = Dataset { name: "locomo".into(), corpora: vec![], queries: vec![] };
    for sample in raw {
        let sid = sample["sample_id"].as_str().map(String::from).unwrap_or_else(|| ds.corpora.len().to_string());
        let conv = sample["conversation"].as_object().context("conversation")?;
        let mut nums: Vec<u32> = conv.keys().filter_map(|k| k.strip_prefix("session_")?.parse::<u32>().ok()).collect();
        nums.sort_unstable();
        let sessions: Vec<Session> = nums
            .iter()
            .map(|n| Session {
                id: format!("D{n}"),
                date: conv.get(&format!("session_{n}_date_time")).and_then(Value::as_str).and_then(locomo_date),
                turns: conv[&format!("session_{n}")]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|t| {
                        let mut text = t["text"].as_str().unwrap_or("").to_string();
                        if let Some(c) = t["blip_caption"].as_str() {
                            text.push_str(&format!(" [shares a photo: {c}]"));
                        }
                        Turn {
                            id: t["dia_id"].as_str().unwrap_or("").to_string(),
                            speaker: t["speaker"].as_str().unwrap_or("").to_string(),
                            text,
                        }
                    })
                    .collect(),
            })
            .collect();
        let idx = ds.corpora.len();
        for (i, qa) in sample["qa"].as_array().into_iter().flatten().enumerate() {
            let cat = qa["category"].as_i64().unwrap_or(0);
            let turns = dia_ids(&qa["evidence"]);
            let mut sess: Vec<String> = vec![];
            for t in &turns {
                let s = t.split(':').next().unwrap_or("").to_string();
                if !sess.contains(&s) {
                    sess.push(s);
                }
            }
            let abstain = cat == 5;
            if !abstain && sess.is_empty() {
                continue; // unannotated question: cannot be scored
            }
            ds.queries.push(Query {
                id: format!("{sid}-q{i}"),
                corpus: idx,
                category: locomo_category(cat).into(),
                question: qa["question"].as_str().unwrap_or("").to_string(),
                date: None,
                answer: if abstain { "Not mentioned in the conversation.".into() } else { text_of(&qa["answer"]) },
                evidence_sessions: if abstain { vec![] } else { sess },
                evidence_turns: if abstain { vec![] } else { turns },
                abstain,
            });
        }
        ds.corpora.push(Corpus { sessions });
    }
    Ok(ds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(lme_date("2023/04/10 (Mon) 23:07"), NaiveDate::from_ymd_opt(2023, 4, 10));
        assert_eq!(locomo_date("1:56 pm on 8 May, 2023"), NaiveDate::from_ymd_opt(2023, 5, 8));
    }

    #[test]
    fn evidence_ids() {
        let v: Value = serde_json::json!(["D8:6; D9:17", "D1:3", "bogus"]);
        assert_eq!(dia_ids(&v), vec!["D8:6", "D9:17", "D1:3"]);
    }

    #[test]
    fn local_suite_is_valid() {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bench/suites/local.json");
        let ds = load_local(&p).unwrap();
        assert!(ds.queries.len() >= 20);
        assert!(ds.queries.iter().any(|q| q.abstain));
    }
}
