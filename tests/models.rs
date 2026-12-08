//! One model for sorting, another for writing: checked with a stand-in for the
//! `claude` binary that records its arguments (no network, no paid call).

use chrono::{TimeZone, Utc};
use second_brain::Brain;
use second_brain::config::Config;
use second_brain::inference::{Provider, Request};
use std::os::unix::fs::PermissionsExt;

fn fake_claude(dir: &std::path::Path) -> std::path::PathBuf {
    let script = dir.join("fake-claude.sh");
    let log = dir.join("args.log");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\ncat > /dev/null\necho \"$*\" >> '{}'\necho '{{\"result\":\"ok\",\"usage\":{{\"input_tokens\":3,\"output_tokens\":1}}}}'\n",
            log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

fn ask(b: &Brain, purpose: &'static str) {
    let req = Request { purpose, system: "s".into(), prompt: purpose.into(), max_output_tokens: 10, json: false };
    b.llm(&req).unwrap();
}

#[test]
fn writing_purposes_use_the_write_model_and_the_rest_the_main_one() {
    let d = tempfile::tempdir().unwrap();
    let script = fake_claude(d.path());
    let mut c = Config::default();
    c.calendar.enabled = false;
    c.provider.model = "claude-haiku-5-5".into();
    c.provider.model_write = "claude-sonnet-5-5".into();
    c.provider.command = Some(script.display().to_string());
    let provider = Provider::from_config(&c.provider).unwrap();
    let home = d.path().join("home");
    let b = Brain::open_with(&home, c, provider, Utc.with_ymd_and_hms(2026, 12, 8, 19, 0, 0).unwrap()).unwrap();
    for p in ["extract", "mail", "hello", "bye", "drafts", "synth_day"] {
        ask(&b, p);
    }
    let args = std::fs::read_to_string(d.path().join("args.log")).unwrap();
    let models: Vec<&str> =
        args.lines().map(|l| l.split("--model ").nth(1).unwrap().split(' ').next().unwrap()).collect();
    assert_eq!(
        models,
        [
            "claude-haiku-5-5",
            "claude-haiku-5-5",
            "claude-sonnet-5-5",
            "claude-sonnet-5-5",
            "claude-sonnet-5-5",
            "claude-sonnet-5-5"
        ]
    );
    let logged: Vec<(String, String)> = b
        .conn
        .prepare("SELECT purpose, model FROM llm_calls ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(logged[0], ("extract".into(), "claude-haiku-5-5".into()));
    assert_eq!(logged[2], ("hello".into(), "claude-sonnet-5-5".into()));

    // Same prompt, other model: not served from the other model's cache.
    let calls_before = args.lines().count();
    ask(&b, "hello");
    let after = std::fs::read_to_string(d.path().join("args.log")).unwrap().lines().count();
    assert_eq!(after, calls_before, "same model and prompt: cached");
}

#[test]
fn without_a_write_model_everything_uses_the_main_one() {
    let mut c = Config::default();
    c.provider.model = "haiku".into();
    let p = Provider::from_config(&c.provider).unwrap();
    assert_eq!(p.with_model("sonnet").model(), "sonnet");
    c.provider.kind = "anthropic-api".into();
    let api = Provider::from_config(&c.provider).unwrap();
    assert_eq!(api.model(), "claude-haiku-5-5");
    assert_eq!(api.with_model("sonnet").model(), "claude-sonnet-5-5");
    assert!(c.provider.model_write.is_empty(), "off unless set");
}
