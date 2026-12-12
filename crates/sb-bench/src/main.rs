//! sb-bench: a reproducible retrieval benchmark for the memory engine.
//!
//!     cargo run --release -p sb-bench -- --suite local
//!     cargo run --release -p sb-bench -- --suite longmemeval --limit 100
//!
//! Offline and deterministic: no model is called. Results go to stdout as a
//! Markdown table and to `bench/results/<suite>.{md,json}`.
//!
//! `--answers` grades final answers instead (calls the Claude CLI, cached):
//!
//!     cargo run --release -p sb-bench -- --suite local --answers
//!     cargo run --release -p sb-bench -- --suite longmemeval --answers --per-category 10

mod answers;
mod dataset;
mod metrics;
mod systems;

use anyhow::{Context, Result, bail};
use metrics::{BUDGETS, KS, SystemReport};
use std::path::{Path, PathBuf};
use std::time::Instant;

struct Args {
    suite: String,
    data: Option<PathBuf>,
    limit: Option<usize>,
    systems: Vec<String>,
    out: PathBuf,
    per_category: Option<usize>,
    answers: bool,
    conditions: Vec<String>,
    model: String,
    judge: String,
    jobs: usize,
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn parse_args() -> Result<Args> {
    let mut a = Args {
        suite: "local".into(),
        data: None,
        limit: None,
        systems: systems::ALL.iter().map(|s| s.to_string()).collect(),
        out: root().join("bench/results"),
        per_category: None,
        answers: false,
        conditions: answers::DEFAULT_CONDITIONS.iter().map(|s| s.to_string()).collect(),
        model: "haiku".into(),
        judge: "sonnet".into(),
        jobs: 4,
    };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let mut val = || it.next().with_context(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--suite" => a.suite = val()?,
            "--data" => a.data = Some(val()?.into()),
            "--limit" => a.limit = Some(val()?.parse()?),
            "--systems" => a.systems = val()?.split(',').map(|s| s.trim().to_string()).collect(),
            "--out" => a.out = val()?.into(),
            "--per-category" => a.per_category = Some(val()?.parse()?),
            "--answers" => a.answers = true,
            "--conditions" => a.conditions = val()?.split(',').map(|s| s.trim().to_string()).collect(),
            "--model" => a.model = val()?,
            "--judge" => a.judge = val()?,
            "--jobs" => a.jobs = val()?.parse()?,
            "-h" | "--help" => {
                println!(
                    "sb-bench [--suite local|longmemeval|locomo] [--data FILE] [--limit N] [--per-category N] [--systems a,b] [--out DIR]\n\
                     \x20        [--answers [--conditions a,b] [--model haiku] [--judge sonnet] [--jobs 4]]\n\
                     systems: {}\nconditions: no-memory, current, engine-<N>k[-chrono] (e.g. engine-4k), oracle",
                    systems::ALL.join(", ")
                );
                std::process::exit(0);
            }
            other => bail!("unknown argument {other}"),
        }
    }
    Ok(a)
}

fn load(a: &Args) -> Result<dataset::Dataset> {
    let data = |default: &str| a.data.clone().unwrap_or_else(|| root().join(default));
    let mut ds = match a.suite.as_str() {
        "local" => dataset::load_local(&data("bench/suites/local.json"))?,
        "longmemeval" => dataset::load_longmemeval(&data("bench/data/longmemeval_s_cleaned.json"))
            .context("run scripts/bench-data.sh first")?,
        "locomo" => {
            dataset::load_locomo(&data("bench/data/locomo10.json")).context("run scripts/bench-data.sh first")?
        }
        other => bail!("unknown suite {other}"),
    };
    if let Some(n) = a.per_category {
        ds.per_category(n);
    }
    if let Some(n) = a.limit {
        ds.truncate(n);
    }
    Ok(ds)
}

fn main() -> Result<()> {
    let a = parse_args()?;
    let ds = load(&a)?;
    let full_ctx: f64 = ds
        .queries
        .iter()
        .map(|q| {
            ds.corpora[q.corpus]
                .sessions
                .iter()
                .map(|s| sb_core::util::est_tokens(&systems::session_text(s)) as f64)
                .sum::<f64>()
        })
        .sum::<f64>()
        / ds.queries.len().max(1) as f64;
    eprintln!("{}: {} questions over {} corpora", ds.name, ds.queries.len(), ds.corpora.len());
    let stem = match (a.per_category, a.limit) {
        (Some(p), _) => format!("{}-{p}pc", ds.name),
        (None, Some(n)) => format!("{}-{n}", ds.name),
        (None, None) => ds.name.clone(),
    };
    if a.answers {
        return run_answers(&a, &ds, &stem);
    }

    let mut reports = vec![];
    for name in &a.systems {
        let mut sys = systems::build(name)?;
        let started = Instant::now();
        let mut scored = vec![];
        for (ci, corpus) in ds.corpora.iter().enumerate() {
            sys.index(corpus)?;
            for q in ds.queries.iter().filter(|q| q.corpus == ci) {
                scored.push(metrics::score(q, &sys.rank(q)?));
            }
        }
        eprintln!("  {name}: {:.1}s", started.elapsed().as_secs_f64());
        reports.push(metrics::summarize(&sys.name(), &scored, sys.scored()));
    }

    let md = markdown(&ds, full_ctx, &reports);
    print!("{md}");
    std::fs::create_dir_all(&a.out)?;
    std::fs::write(a.out.join(format!("{stem}.md")), &md)?;
    let json = serde_json::json!({
        "suite": ds.name,
        "questions": ds.queries.len(),
        "abstention_questions": ds.queries.iter().filter(|q| q.abstain).count(),
        "full_context_tokens": full_ctx,
        "systems": reports,
    });
    std::fs::write(a.out.join(format!("{stem}.json")), serde_json::to_string_pretty(&json)? + "\n")?;
    Ok(())
}

fn run_answers(a: &Args, ds: &dataset::Dataset, stem: &str) -> Result<()> {
    let o = answers::Options { model: a.model.clone(), judge: a.judge.clone(), jobs: a.jobs, judge_batch: 12 };
    let prompts = answers::build_prompts(ds, &a.conditions)?;
    let model = answers::Model::new(&root().join("bench/data/answer-cache.jsonl"))?;
    let graded = answers::run(ds, &prompts, &model, &o);
    let reports = answers::summarize(&graded, &a.conditions);
    let md = answers::markdown(ds, &o, &reports);
    print!("{md}");
    std::fs::create_dir_all(&a.out)?;
    std::fs::write(a.out.join(format!("answers-{stem}.md")), &md)?;
    let json = serde_json::json!({ "suite": ds.name, "model": o.model, "judge": o.judge, "conditions": reports });
    std::fs::write(a.out.join(format!("answers-{stem}.json")), serde_json::to_string_pretty(&json)? + "\n")?;
    // Per-question answers quote the corpus: kept with the (git-ignored) data.
    let detail = root().join(format!("bench/data/answers-{stem}-detail.jsonl"));
    let mut lines = String::new();
    for g in &graded {
        lines.push_str(&serde_json::to_string(g)?);
        lines.push('\n');
    }
    std::fs::write(&detail, lines)?;
    eprintln!("  details: {}", detail.display());
    Ok(())
}

fn markdown(ds: &dataset::Dataset, full_ctx: f64, reports: &[SystemReport]) -> String {
    let abst = ds.queries.iter().filter(|q| q.abstain).count();
    let mut s = format!(
        "# {}\n\n{} questions ({} answerable, {} without an answer). Full context: {:.0} tokens per question on average.\n\
         Scores are on the top-k units a system returns (turns or sessions); tok = tokens those units cost.\n\n",
        ds.name,
        ds.queries.len(),
        ds.queries.len() - abst,
        abst,
        full_ctx
    );
    s.push_str(
        "| system | any@1 | any@5 | any@10 | all@5 | all@10 | nDCG@5 | turn@5 | tok@5 | tok@10 | abstain AUROC |\n",
    );
    s.push_str("|---|---|---|---|---|---|---|---|---|---|---|\n");
    let f = |x: f64| format!("{x:.3}");
    for r in reports {
        let at = |k: usize| &r.overall.at[&k];
        s.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | {} | {} | {:.0} | {:.0} | {} |\n",
            r.system,
            f(at(1).recall_any),
            f(at(5).recall_any),
            f(at(10).recall_any),
            f(at(5).recall_all),
            f(at(10).recall_all),
            f(at(5).ndcg),
            at(5).turn_recall.map(f).unwrap_or_else(|| "–".into()),
            at(5).tokens,
            at(10).tokens,
            r.abstention_auroc.map(f).unwrap_or_else(|| "–".into()),
        ));
    }
    s.push_str("\nAt a fixed token budget (units taken in rank order while they fit):\n\n| system | any@1k | all@1k | any@4k | all@4k | any@16k | all@16k |\n|---|---|---|---|---|---|---|\n");
    for r in reports {
        let b = |t: usize| &r.overall.budget[&t];
        s.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | {} |\n",
            r.system,
            f(b(1000).recall_any),
            f(b(1000).recall_all),
            f(b(4000).recall_any),
            f(b(4000).recall_all),
            f(b(16000).recall_any),
            f(b(16000).recall_all),
        ));
    }
    let cats: Vec<&String> = reports.first().map(|r| r.by_category.keys().collect()).unwrap_or_default();
    if cats.len() > 1 {
        s.push_str("\nRecall all within 4k tokens, by question category:\n\n| category | n |");
        for r in reports {
            s.push_str(&format!(" {} |", r.system));
        }
        s.push_str(&format!("\n|---|---|{}\n", "---|".repeat(reports.len())));
        for c in cats {
            let n = reports[0].by_category[c].questions;
            s.push_str(&format!("| {c} | {n} |"));
            for r in reports {
                s.push_str(&format!(" {} |", f(r.by_category[c].budget[&4000].recall_all)));
            }
            s.push('\n');
        }
    }
    debug_assert!(KS.contains(&5) && KS.contains(&10) && BUDGETS == [1000, 4000, 16000]);
    s
}
