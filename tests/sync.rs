//! Journal sync through git: a bare repository stands in for GitHub and a
//! plain clone for the phone app. No network.

use chrono::{TimeZone, Utc};
use second_brain::config::Config;
use second_brain::inference::Provider;
use second_brain::{Brain, sync};
use std::path::{Path, PathBuf};
use std::process::Command;

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=phone", "-c", "user.email=phone@test", "-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).into_owned()
}

struct Setup {
    _tmp: tempfile::TempDir,
    brain: Brain,
    remote: PathBuf,
    phone: PathBuf,
}

impl Setup {
    fn journal(&self, name: &str) -> PathBuf {
        sync::dir(&self.brain).join(name)
    }
    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.journal(name)).unwrap()
    }
    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.journal(name), text).unwrap();
    }
    /// The phone pulls, edits a file, commits and pushes.
    fn phone_edit(&self, name: &str, text: &str) {
        git(&self.phone, &["pull", "--quiet", "--no-rebase"]);
        std::fs::write(self.phone.join(name), text).unwrap();
        git(&self.phone, &["add", "-A"]);
        git(&self.phone, &["commit", "--quiet", "-m", "phone"]);
        git(&self.phone, &["push", "--quiet"]);
    }
    fn phone_read(&self, name: &str) -> String {
        git(&self.phone, &["pull", "--quiet", "--no-rebase"]);
        std::fs::read_to_string(self.phone.join(name)).unwrap()
    }
}

/// A brain whose journal is synced with a fresh bare remote, and a phone clone.
fn setup() -> Setup {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let remote = tmp.path().join("remote.git");
    std::fs::create_dir_all(home.join("vault/journal")).unwrap();
    std::fs::write(home.join("vault/journal/2026-11-25.md"), "# Wednesday 25 November 2026\n\nFirst note.\n").unwrap();
    git(tmp.path(), &["init", "--quiet", "--bare", "-b", "main", remote.to_str().unwrap()]);
    let now = Utc.with_ymd_and_hms(2026, 11, 26, 9, 0, 0).unwrap();
    let brain =
        Brain::open_with(&home, Config::default(), Provider::Mock(std::sync::Arc::new(|_| Ok("{}".into()))), now)
            .unwrap();
    let rep = sync::init(&brain, remote.to_str().unwrap()).unwrap();
    assert!(rep.committed && rep.pushed, "{rep:?}");
    let phone = tmp.path().join("phone");
    git(tmp.path(), &["clone", "--quiet", remote.to_str().unwrap(), phone.to_str().unwrap()]);
    Setup { _tmp: tmp, brain, remote, phone }
}

#[test]
fn init_publishes_the_journal_with_union_merges() {
    let s = setup();
    assert_eq!(std::fs::read_to_string(s.phone.join("2026-11-25.md")).unwrap(), s.read("2026-11-25.md"));
    assert!(std::fs::read_to_string(s.phone.join(".gitattributes")).unwrap().contains("*.md text eol=lf merge=union"));
    assert!(s.remote.exists());
    assert_eq!(sync::status(&s.brain), sync::Status::Ok { at: Some("2026-11-26T09:00:00Z".into()) });
    // Nothing to do: no commit, no push.
    let rep = sync::sync(&s.brain).unwrap();
    assert!(!rep.committed && !rep.pushed && rep.pulled.is_empty());
}

#[test]
fn notes_written_on_the_phone_arrive_and_pc_edits_leave() {
    let s = setup();
    s.phone_edit("2026-11-26.md", "# Thursday 26 November 2026\n\n- [ ] Call the bank\n");
    let rep = sync::sync(&s.brain).unwrap();
    assert_eq!(rep.pulled, vec![s.journal("2026-11-26.md")]);
    assert!(s.read("2026-11-26.md").contains("Call the bank"));

    s.write("2026-11-26.md", "# Thursday 26 November 2026\n\n- [x] Call the bank\n");
    let rep = sync::sync(&s.brain).unwrap();
    assert!(rep.committed && rep.pushed);
    assert!(s.phone_read("2026-11-26.md").contains("- [x] Call the bank"));
}

#[test]
fn edits_in_different_places_merge_cleanly() {
    let s = setup();
    let base = "# Thursday 26 November 2026\n\nMorning.\n\n- [ ] Task A\n\nAfternoon.\n\nEvening.\n";
    s.phone_edit("2026-11-26.md", base);
    sync::sync(&s.brain).unwrap();

    // PC ticks a task while the phone (offline) appends at the end.
    s.write("2026-11-26.md", &base.replace("- [ ] Task A", "- [x] Task A"));
    s.phone_edit("2026-11-26.md", &format!("{base}\nIdea: written on the phone\n"));
    let rep = sync::sync(&s.brain).unwrap();

    let merged = s.read("2026-11-26.md");
    assert!(merged.contains("- [x] Task A") && !merged.contains("- [ ] Task A"), "{merged}");
    assert!(merged.contains("Idea: written on the phone"), "{merged}");
    assert!(rep.review.is_empty() && rep.pushed, "{rep:?}");
    assert_eq!(s.phone_read("2026-11-26.md"), merged);
}

#[test]
fn same_line_edits_keep_both_versions_and_ask_for_a_look() {
    let s = setup();
    s.phone_edit("2026-11-26.md", "# Thursday\n\nMeeting at 10.\n");
    sync::sync(&s.brain).unwrap();

    s.write("2026-11-26.md", "# Thursday\n\nMeeting at 11 (moved).\n");
    s.phone_edit("2026-11-26.md", "# Thursday\n\nMeeting at 10 with Paul.\n");
    let rep = sync::sync(&s.brain).unwrap();

    let merged = s.read("2026-11-26.md");
    assert!(merged.contains("Meeting at 11 (moved).") && merged.contains("Meeting at 10 with Paul."), "{merged}");
    assert!(!merged.contains("<<<<<<<") && !merged.contains(">>>>>>>"), "{merged}");
    assert_eq!(rep.review, vec!["2026-11-26.md".to_string()]);
    assert_eq!(sync::status(&s.brain), sync::Status::Review(vec!["2026-11-26.md".into()]));
    assert_eq!(s.phone_read("2026-11-26.md"), merged);

    // Cleaning the note up clears the review.
    s.write("2026-11-26.md", "# Thursday\n\nMeeting at 11 with Paul.\n");
    assert!(sync::pending_review(&s.brain).is_empty());
    sync::sync(&s.brain).unwrap();
    assert!(matches!(sync::status(&s.brain), sync::Status::Ok { .. }));
}

#[test]
fn the_same_new_day_created_on_both_sides_is_merged() {
    let s = setup();
    s.write("2026-11-27.md", "# Friday 27 November 2026\n\nWritten on the PC.\n");
    s.phone_edit("2026-11-27.md", "# Friday 27 November 2026\n\nWritten on the phone.\n");
    sync::sync(&s.brain).unwrap();
    let merged = s.read("2026-11-27.md");
    assert_eq!(merged.matches("# Friday 27 November 2026").count(), 1, "{merged}");
    assert!(merged.contains("Written on the PC.") && merged.contains("Written on the phone."), "{merged}");
}

#[test]
fn a_note_deleted_on_one_side_and_edited_on_the_other_is_kept() {
    let s = setup();
    std::fs::remove_file(s.journal("2026-11-25.md")).unwrap();
    s.phone_edit("2026-11-25.md", "# Wednesday 25 November 2026\n\nFirst note, edited on the phone.\n");
    sync::sync(&s.brain).unwrap();
    assert!(s.read("2026-11-25.md").contains("edited on the phone"));
}

#[test]
fn offline_keeps_local_commits_and_reports_the_error() {
    let s = setup();
    std::fs::rename(&s.remote, s.remote.with_extension("away")).unwrap();
    s.write("2026-11-26.md", "# Thursday\n\nOffline note.\n");
    assert!(sync::sync(&s.brain).is_err());
    assert!(matches!(sync::status(&s.brain), sync::Status::Error(_)));

    std::fs::rename(s.remote.with_extension("away"), &s.remote).unwrap();
    let rep = sync::sync(&s.brain).unwrap();
    assert!(rep.pushed, "{rep:?}");
    assert!(s.phone_read("2026-11-26.md").contains("Offline note."));
    assert!(matches!(sync::status(&s.brain), sync::Status::Ok { .. }));
}

#[test]
fn a_phone_that_set_up_first_is_joined() {
    // The phone created the repository; the PC journal already has notes.
    let tmp = tempfile::tempdir().unwrap();
    let remote = tmp.path().join("remote.git");
    git(tmp.path(), &["init", "--quiet", "--bare", "-b", "main", remote.to_str().unwrap()]);
    let phone = tmp.path().join("phone");
    git(tmp.path(), &["clone", "--quiet", remote.to_str().unwrap(), phone.to_str().unwrap()]);
    std::fs::write(phone.join(".gitattributes"), sync::ATTRIBUTES).unwrap();
    std::fs::write(phone.join("2026-11-26.md"), "# Thursday\n\nFrom the phone.\n").unwrap();
    git(&phone, &["add", "-A"]);
    git(&phone, &["commit", "--quiet", "-m", "phone"]);
    git(&phone, &["push", "--quiet", "-u", "origin", "main"]);

    let home = tmp.path().join("home");
    std::fs::create_dir_all(home.join("vault/journal")).unwrap();
    std::fs::write(home.join("vault/journal/2026-11-25.md"), "# Wednesday\n\nFrom the PC.\n").unwrap();
    let now = Utc.with_ymd_and_hms(2026, 11, 26, 9, 0, 0).unwrap();
    let brain =
        Brain::open_with(&home, Config::default(), Provider::Mock(std::sync::Arc::new(|_| Ok("{}".into()))), now)
            .unwrap();
    let rep = sync::init(&brain, remote.to_str().unwrap()).unwrap();
    assert!(rep.pushed, "{rep:?}");
    assert!(std::fs::read_to_string(home.join("vault/journal/2026-11-26.md")).unwrap().contains("From the phone."));
    git(&phone, &["pull", "--quiet", "--no-rebase"]);
    assert!(std::fs::read_to_string(phone.join("2026-11-25.md")).unwrap().contains("From the PC."));
}
