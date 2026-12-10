//! Scores computed on the top-k *units* a system returns (turns or sessions), so
//! a turn-level system is judged on what it would really put in a prompt.

use crate::dataset::Query;
use crate::systems::Unit;
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};

pub const KS: &[usize] = &[1, 3, 5, 10];
/// Token budgets: what a prompt can afford for memory.
pub const BUDGETS: &[usize] = &[1000, 4000, 16000];

/// Recall when units are taken in rank order until the next one would exceed the budget.
#[derive(Debug, Clone, Default, Serialize)]
pub struct AtBudget {
    pub recall_any: f64,
    pub recall_all: f64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AtK {
    /// At least one evidence session among the top-k units.
    pub recall_any: f64,
    /// Every evidence session among the top-k units.
    pub recall_all: f64,
    /// Binary relevance at session level, each session credited once.
    pub ndcg: f64,
    /// Share of evidence turns covered (a session unit covers all its turns).
    pub turn_recall: Option<f64>,
    pub tokens: f64,
}

pub struct Scored {
    pub id: String,
    pub category: String,
    pub abstain: bool,
    pub top_score: f64,
    pub at: Vec<AtK>,
    pub budget: Vec<AtBudget>,
}

pub fn score(q: &Query, units: &[Unit]) -> Scored {
    let ev: HashSet<&str> = q.evidence_sessions.iter().map(String::as_str).collect();
    let ev_turns: HashSet<&str> = q.evidence_turns.iter().map(String::as_str).collect();
    let at = KS
        .iter()
        .map(|&k| {
            let top = &units[..k.min(units.len())];
            let mut seen = HashSet::new();
            let mut dcg = 0.0;
            for (i, u) in top.iter().enumerate() {
                if ev.contains(u.session.as_str()) && seen.insert(u.session.as_str()) {
                    dcg += 1.0 / ((i + 2) as f64).log2();
                }
            }
            let ideal: f64 = (0..ev.len().min(k)).map(|i| 1.0 / ((i + 2) as f64).log2()).sum();
            let turn_recall = (!ev_turns.is_empty()).then(|| {
                let covered = ev_turns
                    .iter()
                    .filter(|t| {
                        top.iter().any(|u| match &u.turn {
                            Some(id) => id == *t,
                            None => {
                                t.split_once('#').map(|(s, _)| s).or_else(|| t.split_once(':').map(|(s, _)| s))
                                    == Some(u.session.as_str())
                            }
                        })
                    })
                    .count();
                covered as f64 / ev_turns.len() as f64
            });
            AtK {
                recall_any: f64::from(u8::from(!seen.is_empty())),
                recall_all: f64::from(u8::from(!ev.is_empty() && seen.len() == ev.len())),
                ndcg: if ideal > 0.0 { dcg / ideal } else { 0.0 },
                turn_recall,
                tokens: top.iter().map(|u| u.tokens as f64).sum(),
            }
        })
        .collect();
    Scored {
        id: q.id.clone(),
        category: q.category.clone(),
        abstain: q.abstain,
        top_score: units.first().map(|u| u.score).unwrap_or(f64::NEG_INFINITY),
        at,
        budget: BUDGETS
            .iter()
            .map(|&b| {
                let mut used = 0;
                let mut found = HashSet::new();
                for u in units {
                    used += u.tokens;
                    if used > b {
                        break;
                    }
                    if ev.contains(u.session.as_str()) {
                        found.insert(u.session.as_str());
                    }
                }
                AtBudget {
                    recall_any: f64::from(u8::from(!found.is_empty())),
                    recall_all: f64::from(u8::from(!ev.is_empty() && found.len() == ev.len())),
                }
            })
            .collect(),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Summary {
    pub questions: usize,
    pub at: BTreeMap<usize, AtK>,
    pub budget: BTreeMap<usize, AtBudget>,
}

fn mean(rows: &[&Scored]) -> Summary {
    let n = rows.len().max(1) as f64;
    let at = KS
        .iter()
        .enumerate()
        .map(|(i, &k)| {
            let tr: Vec<f64> = rows.iter().filter_map(|r| r.at[i].turn_recall).collect();
            let a = AtK {
                recall_any: rows.iter().map(|r| r.at[i].recall_any).sum::<f64>() / n,
                recall_all: rows.iter().map(|r| r.at[i].recall_all).sum::<f64>() / n,
                ndcg: rows.iter().map(|r| r.at[i].ndcg).sum::<f64>() / n,
                turn_recall: (!tr.is_empty()).then(|| tr.iter().sum::<f64>() / tr.len() as f64),
                tokens: rows.iter().map(|r| r.at[i].tokens).sum::<f64>() / n,
            };
            (k, a)
        })
        .collect();
    let budget = BUDGETS
        .iter()
        .enumerate()
        .map(|(i, &b)| {
            let a = AtBudget {
                recall_any: rows.iter().map(|r| r.budget[i].recall_any).sum::<f64>() / n,
                recall_all: rows.iter().map(|r| r.budget[i].recall_all).sum::<f64>() / n,
            };
            (b, a)
        })
        .collect();
    Summary { questions: rows.len(), at, budget }
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemReport {
    pub system: String,
    pub overall: Summary,
    pub by_category: BTreeMap<String, Summary>,
    /// Probability that an answerable question gets a higher top score than an
    /// unanswerable one (0.5 = the score says nothing about abstention).
    pub abstention_auroc: Option<f64>,
    /// Answerable questions with no evidence session in the top 5 units.
    pub missed_at_5: Vec<String>,
}

pub fn summarize(system: &str, scored: &[Scored], scored_system: bool) -> SystemReport {
    let answerable: Vec<&Scored> = scored.iter().filter(|s| !s.abstain).collect();
    let mut cats: BTreeMap<String, Vec<&Scored>> = BTreeMap::new();
    for s in &answerable {
        cats.entry(s.category.clone()).or_default().push(s);
    }
    let neg: Vec<f64> = scored.iter().filter(|s| s.abstain).map(|s| s.top_score).collect();
    let pos: Vec<f64> = answerable.iter().map(|s| s.top_score).collect();
    let auroc = (scored_system && !neg.is_empty() && !pos.is_empty()).then(|| {
        let mut wins = 0.0;
        for p in &pos {
            for n in &neg {
                wins += if p > n {
                    1.0
                } else if p == n {
                    0.5
                } else {
                    0.0
                };
            }
        }
        wins / (pos.len() * neg.len()) as f64
    });
    SystemReport {
        system: system.into(),
        overall: mean(&answerable),
        by_category: cats.into_iter().map(|(c, rows)| (c, mean(&rows))).collect(),
        abstention_auroc: auroc,
        missed_at_5: answerable.iter().filter(|s| s.at[2].recall_any == 0.0).map(|s| s.id.clone()).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(ev: &[&str]) -> Query {
        Query {
            id: "q".into(),
            corpus: 0,
            category: "c".into(),
            question: String::new(),
            date: None,
            answer: String::new(),
            evidence_sessions: ev.iter().map(|s| s.to_string()).collect(),
            evidence_turns: vec![],
            abstain: false,
        }
    }

    fn u(s: &str) -> Unit {
        Unit { session: s.into(), turn: None, score: 1.0, tokens: 10 }
    }

    #[test]
    fn perfect_and_partial() {
        let s = score(&q(&["a", "b"]), &[u("a"), u("b"), u("c")]);
        assert_eq!(s.at[0].recall_any, 1.0);
        assert_eq!(s.at[0].recall_all, 0.0);
        assert_eq!(s.at[1].recall_all, 1.0);
        assert!((s.at[1].ndcg - 1.0).abs() < 1e-9);
        assert_eq!(s.at[1].tokens, 30.0);
        let s = score(&q(&["a", "b"]), &[u("a"), u("c"), u("b")]);
        assert_eq!(s.budget[0].recall_all, 1.0, "30 tokens fit in 1000");
    }

    #[test]
    fn a_session_is_credited_once() {
        let s = score(&q(&["a", "b"]), &[u("a"), u("a"), u("b")]);
        assert_eq!(s.at[1].recall_all, 1.0);
        assert!(s.at[1].ndcg < 1.0);
    }
}
