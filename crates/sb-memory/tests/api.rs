//! The public API, end to end, with a rule-based extractor (no model).
use anyhow::Result;
use chrono::NaiveDate;
use sb_memory::{ForgetOutcome, Memory, Selector};
use std::path::Path;

fn rules(_system: &str, prompt: &str) -> Result<String> {
    let mut items = vec![];
    for line in prompt.lines() {
        let Some((n, text)) = line.strip_prefix('[').and_then(|l| l.split_once("] ")) else { continue };
        if let Some(city) = ["Lyon", "Grenoble"].into_iter().find(|c| text.contains(c)) {
            items.push(format!(r#"{{"t":"profile","b":{n},"key":"home_city","value":"{city}"}}"#));
        }
        if text.contains("dentist") {
            items.push(format!(r#"{{"t":"event","b":{n},"text":"Dentist: one cavity"}}"#));
        }
    }
    Ok(format!(r#"{{"items":[{}]}}"#, items.join(",")))
}

fn never(_: &str, _: &str) -> Result<String> {
    panic!("the model must not be called")
}

fn day(m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2027, m, d).unwrap()
}

fn filled(home: &Path) -> Memory {
    let mem = Memory::open(home, Some(Box::new(rules))).unwrap();
    mem.write(day(1, 4), "I live in Lyon.").unwrap();
    mem.write(day(2, 3), "Went to the dentist, one cavity.").unwrap();
    mem.write(day(3, 1), "Moving to Grenoble in May.").unwrap();
    let r = mem.ingest().unwrap();
    assert_eq!((r.new_paragraphs, r.pending), (3, 0));
    mem
}

fn city_versions(mem: &Memory) -> Vec<(String, String)> {
    let hit = mem.search("home_city", 10).unwrap().into_iter().find(|h| h.kind == "memory").unwrap();
    mem.history(hit.id).unwrap().into_iter().map(|v| (v.content, v.status)).collect()
}

#[test]
fn context_history_and_correction() {
    let dir = tempfile::tempdir().unwrap();
    let mem = filled(dir.path());

    let ctx = mem.context("Where do I live?").unwrap();
    assert!(ctx.whole, "a small memory is given whole");
    assert!(ctx.text.contains("[2027-01-04] I live in Lyon. (journal/2027-01-04.md:3)"));
    assert_eq!(ctx.sources.len(), 3);

    assert_eq!(city_versions(&mem), vec![("Lyon".into(), "superseded".into()), ("Grenoble".into(), "active".into())]);
    let hit = mem.search("home_city", 10).unwrap().into_iter().find(|h| h.kind == "memory").unwrap();
    let last = mem.history(hit.id).unwrap().pop().unwrap();
    assert_eq!(last.date, "2027-03-01", "versions carry the date of their note");
    let new = mem.correct(last.id, "Grenoble, from May 2027").unwrap();
    let h = mem.history(new).unwrap();
    assert_eq!(h.len(), 3);
    assert_eq!((h[2].origin.as_str(), h[2].status.as_str()), ("user", "active"));
    assert_eq!(h[2].source, h[1].source, "a correction keeps the source of what it corrects");

    let dentist = mem.search("cavity", 10).unwrap().into_iter().find(|h| h.kind == "memory").unwrap();
    mem.retract(dentist.id).unwrap();
    assert!(mem.search("cavity", 10).unwrap().iter().all(|h| h.kind != "memory"));
}

#[test]
fn export_rebuilds_without_the_model() {
    let a = tempfile::tempdir().unwrap();
    let mem = filled(a.path());
    let hit = mem.search("home_city", 10).unwrap().into_iter().find(|h| h.kind == "memory").unwrap();
    let last = mem.history(hit.id).unwrap().pop().unwrap();
    mem.correct(last.id, "Grenoble, from May 2027").unwrap();
    let mut export = vec![];
    mem.export(&mut export).unwrap();

    let b = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(b.path().join("vault")).unwrap();
    copy_dir(&a.path().join("vault/journal"), &b.path().join("vault/journal"));
    let mut rebuilt = Memory::open(b.path(), Some(Box::new(never))).unwrap();
    let rep = rebuilt.import(&export[..]).unwrap();
    assert_eq!((rep.replayed, rep.corrections), (3, 1));
    assert_eq!(city_versions(&rebuilt), city_versions(&mem));
    assert_eq!(rebuilt.context("x").unwrap().text, mem.context("x").unwrap().text);
}

#[test]
fn forget_erases_and_dry_run_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let mem = filled(dir.path());
    let what = Selector::Text("dentist".into());

    let ForgetOutcome::Planned(plan) = mem.forget(&what, true, false).unwrap() else { panic!("dry run") };
    assert_eq!(plan.blocks.len(), 1);
    assert!(mem.context("teeth").unwrap().text.contains("dentist"), "a dry run changes nothing");

    let ForgetOutcome::Done(rep) = mem.forget(&what, false, false).unwrap() else { panic!("run") };
    assert_eq!(rep.blocks, 1);
    assert!(rep.failures.is_empty(), "{:?}", rep.failures);
    assert!(!mem.context("teeth").unwrap().text.contains("dentist"));
    assert!(mem.search("cavity", 10).unwrap().is_empty());
    let note = std::fs::read_to_string(dir.path().join("vault/journal/2027-02-03.md")).unwrap();
    assert!(!note.contains("dentist"));
    assert_eq!(mem.ingest().unwrap().model_calls, 0, "nothing comes back");
    assert_eq!(city_versions(&mem).len(), 2, "other memories are untouched");
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
    }
}
