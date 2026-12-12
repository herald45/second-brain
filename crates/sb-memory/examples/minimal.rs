//! Embed the memory engine in your own project, offline.
//!
//!     cargo run -p sb-memory --example minimal
//!
//! The "extractor" here is a few rules so that the example runs without any
//! model. In a real application, call your model there: it receives the
//! engine's instructions and the new paragraphs and returns JSON.
use anyhow::Result;
use chrono::NaiveDate;
use sb_memory::{ForgetOutcome, Memory, Selector};

/// Stands in for a model: one profile fact per paragraph that names a city.
fn rules(_system: &str, prompt: &str) -> Result<String> {
    let mut items = vec![];
    // Paragraphs arrive numbered: "[1] …", "[2] …".
    for line in prompt.lines() {
        let Some((n, text)) = line.strip_prefix('[').and_then(|l| l.split_once("] ")) else { continue };
        for city in ["Lyon", "Grenoble", "Seville"] {
            if text.contains(&format!("in {city}")) || text.contains(&format!("to {city}")) {
                items.push(format!(r#"{{"t":"profile","b":{n},"key":"home_city","value":"{city}"}}"#));
            }
        }
    }
    Ok(format!(r#"{{"items":[{}]}}"#, items.join(",")))
}

fn main() -> Result<()> {
    let home = std::env::temp_dir().join("sb-memory-minimal");
    let _ = std::fs::remove_dir_all(&home);
    let mem = Memory::open(&home, Some(Box::new(rules)))?;

    // 1. Write notes (or drop Markdown files in home/vault/journal yourself).
    let day = |m, d| NaiveDate::from_ymd_opt(2027, m, d).unwrap();
    mem.write(day(1, 4), "I live in Lyon, rent is 950 euros.")?;
    mem.write(day(3, 1), "Decided to move to Grenoble in May.")?;
    mem.write(day(3, 15), "The move is cancelled, we stay in Lyon.")?;
    let r = mem.ingest()?;
    println!("ingested: {} paragraphs, {} memories, {} model calls", r.new_paragraphs, r.new_memories, r.model_calls);

    // 2. Evidence for a question, dated and sourced: give it to your model.
    let ctx = mem.context("Where do I live?")?;
    println!("\nevidence ({} tokens, whole memory: {}):\n{}", ctx.tokens, ctx.whole, ctx.text);

    // 3. History of a fact: each later note superseded the previous value.
    let hit = mem.search("home_city", 5)?.into_iter().find(|h| h.kind == "memory").expect("a memory");
    for v in mem.history(hit.id)? {
        println!("{} [{}] {} ({})", v.date, v.status, v.content, v.source.unwrap_or_default());
    }

    // 4. Correct it by hand; the old text stays in the history.
    let current = mem.history(hit.id)?.into_iter().last().expect("a version");
    mem.correct(current.id, "home_city: Lyon (7th district)")?;

    // 5. Export: with the notes, it rebuilds the memory with no model call.
    let mut export = vec![];
    mem.export(&mut export)?;
    println!("\nexport: {} bytes", export.len());

    // 6. Forget a paragraph for good: notes, memory, index, then a byte check.
    let what = Selector::Text("rent is 950".into());
    if let ForgetOutcome::Done(rep) = mem.forget(&what, false, false)? {
        println!("forgot {} paragraph(s); left anywhere: {}", rep.blocks, rep.failures.len());
    }
    Ok(())
}
