//! Two-way sync of `vault/journal` through git, shared with the phone app.
//!
//! Each side commits its own edits, fetches the other side's commits and joins
//! them with a three-way merge (common ancestor, mine, theirs), so edits in
//! different places of the same note merge cleanly. `.gitattributes` selects
//! git's `union` driver for Markdown: when both sides changed the *same* lines,
//! both versions are kept one after the other (never conflict markers) and the
//! file is listed for review until it is edited again. Every version stays in
//! the history, so nothing is lost.

use crate::brain::Brain;
use crate::db::{kv_get, kv_set};
use crate::util::{sha256_hex, ts};
use anyhow::{Context, Result, bail};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Shared with the phone app, which writes the same file.
pub const ATTRIBUTES: &str = "# Journals merge line by line; when both sides edit the same lines, both are kept.\n*.md text eol=lf merge=union\n";
const IGNORE: &str = "*.swp\n*~\n.DS_Store\n";
const TIMEOUT: Duration = Duration::from_secs(90);
const KV_OK: &str = "sync_last_ok";
const KV_ERR: &str = "sync_error";
const KV_REVIEW: &str = "sync_review";

#[derive(Debug, Default)]
pub struct Report {
    /// Local edits were committed.
    pub committed: bool,
    /// Journal files changed by the other side (absolute paths).
    pub pulled: Vec<PathBuf>,
    pub pushed: bool,
    /// Files where both sides edited the same lines (both versions kept).
    pub review: Vec<String>,
}

impl Report {
    pub fn summary(&self) -> String {
        let mut parts = vec![];
        if self.committed {
            parts.push("local edits committed".to_string());
        }
        if !self.pulled.is_empty() {
            let names: Vec<String> =
                self.pulled.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).collect();
            parts.push(format!("{} received ({})", names.len(), names.join(", ")));
        }
        if self.pushed {
            parts.push("sent".into());
        }
        if parts.is_empty() {
            parts.push("already up to date".into());
        }
        let mut s = format!("journal sync: {}", parts.join(", "));
        if !self.review.is_empty() {
            s.push_str(&format!(
                "\nboth sides edited the same lines, both versions kept - check: {}",
                self.review.join(", ")
            ));
        }
        s
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Not set up or paused.
    Off,
    Ok {
        at: Option<String>,
    },
    /// Merged files waiting for a look.
    Review(Vec<String>),
    Error(String),
}

pub fn dir(brain: &Brain) -> PathBuf {
    brain.vault().join("journal")
}

pub fn is_set_up(brain: &Brain) -> bool {
    let d = dir(brain);
    d.join(".git").exists() && git(&d, brain).remote_url().is_some()
}

/// Whether the daemon and dashboard should sync.
pub fn active(brain: &Brain) -> bool {
    brain.cfg.sync.enabled && is_set_up(brain)
}

/// Make `vault/journal` a repository synced with `url`, then sync once.
pub fn init(brain: &Brain, url: &str) -> Result<Report> {
    let d = dir(brain);
    std::fs::create_dir_all(&d)?;
    let g = git(&d, brain);
    if !d.join(".git").exists() {
        g.run(&["init", "--quiet", "-b", &brain.cfg.sync.branch])?;
    }
    let attrs = d.join(".gitattributes");
    let cur = std::fs::read_to_string(&attrs).unwrap_or_default();
    if !cur.contains("merge=union") {
        let sep = if cur.is_empty() || cur.ends_with('\n') { "" } else { "\n" };
        std::fs::write(&attrs, format!("{cur}{sep}{ATTRIBUTES}"))?;
    }
    if !d.join(".gitignore").exists() {
        std::fs::write(d.join(".gitignore"), IGNORE)?;
    }
    if g.remote_url().is_some() {
        g.run(&["remote", "set-url", "origin", url])?;
    } else {
        g.run(&["remote", "add", "origin", url])?;
    }
    sync(brain)
}

/// Commit local edits, merge the other side's, push. The outcome is recorded
/// for the dashboard (`status`).
pub fn sync(brain: &Brain) -> Result<Report> {
    if !brain.cfg.sync.enabled {
        bail!("journal sync is paused ([sync] enabled = false in config.toml)");
    }
    if !is_set_up(brain) {
        bail!("journal sync is not set up: run `sb sync init <git url>`");
    }
    let r = run(brain);
    let c = &brain.conn;
    match &r {
        Ok(rep) => {
            kv_set(c, KV_OK, &ts(brain.now()))?;
            kv_set(c, KV_ERR, "")?;
            let mut review = load_review(brain);
            for f in &rep.review {
                let content = std::fs::read_to_string(dir(brain).join(f)).unwrap_or_default();
                review.insert(f.clone(), sha256_hex(&content));
            }
            kv_set(c, KV_REVIEW, &serde_json::to_string(&review)?)?;
        }
        Err(e) => kv_set(c, KV_ERR, &format!("{e:#}"))?,
    }
    r
}

/// Last outcome, for the dashboard. Merged files drop off the review list as
/// soon as they are edited.
pub fn status(brain: &Brain) -> Status {
    if !active(brain) {
        return Status::Off;
    }
    let c = &brain.conn;
    if let Ok(Some(e)) = kv_get(c, KV_ERR)
        && !e.is_empty()
    {
        return Status::Error(e);
    }
    let review = pending_review(brain);
    if !review.is_empty() {
        return Status::Review(review);
    }
    Status::Ok { at: kv_get(c, KV_OK).ok().flatten() }
}

/// Files merged on both sides and not edited since.
pub fn pending_review(brain: &Brain) -> Vec<String> {
    let all = load_review(brain);
    let d = dir(brain);
    let left: BTreeMap<String, String> = all
        .iter()
        .filter(|(f, h)| std::fs::read_to_string(d.join(f)).is_ok_and(|s| &sha256_hex(&s) == *h))
        .map(|(f, h)| (f.clone(), h.clone()))
        .collect();
    if left.len() != all.len() {
        let _ = serde_json::to_string(&left).map(|s| kv_set(&brain.conn, KV_REVIEW, &s));
    }
    left.into_keys().collect()
}

fn load_review(brain: &Brain) -> BTreeMap<String, String> {
    kv_get(&brain.conn, KV_REVIEW).ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn run(brain: &Brain) -> Result<Report> {
    let d = dir(brain);
    let g = git(&d, brain);
    let branch = brain.cfg.sync.branch.as_str();
    let remote = format!("refs/remotes/origin/{branch}");
    let mut rep = Report::default();

    // A merge interrupted earlier (crash, power loss) is finished first.
    if d.join(".git/MERGE_HEAD").exists() {
        finish_merge(&g, "")?;
    }
    rep.committed = commit_local(&g, brain)?;

    let mut last_err = String::new();
    for _ in 0..3 {
        g.run(&["fetch", "--quiet", "origin"]).context("cannot reach the sync remote")?;
        let has_remote = g.ok(&["rev-parse", "--verify", "--quiet", &remote]);
        let head = g.rev("HEAD");
        let Some(rem) = has_remote.then(|| g.rev(&remote)).flatten() else {
            // Empty remote: publish what we have.
            if head.is_some() {
                g.run(&["push", "--quiet", "-u", "origin", &format!("HEAD:refs/heads/{branch}")])?;
                rep.pushed = true;
            }
            return Ok(rep);
        };
        let Some(head) = head else {
            // Nothing local yet: start from the remote.
            g.run(&["checkout", "--quiet", "-B", branch, &rem])?;
            rep.pulled = g.files(&["ls-tree", "-r", "-z", "--name-only", "HEAD"])?.iter().map(|f| d.join(f)).collect();
            return Ok(rep);
        };
        if head == rem {
            return Ok(rep);
        }
        if g.is_ancestor(&head, &rem) {
            g.run(&["merge", "--quiet", "--ff-only", &rem])?;
        } else if !g.is_ancestor(&rem, &head) {
            let both = conflicting(&g, &head, &rem)?;
            let msg = format!("{}: merge", brain.cfg.sync.device);
            let out =
                g.cmd(&["merge", "--quiet", "--no-edit", "--no-ff", "--allow-unrelated-histories", "-m", &msg, &rem])?;
            if !out.ok {
                finish_merge(&g, &out.err)?;
            }
            for f in both {
                if !rep.review.contains(&f) {
                    rep.review.push(f);
                }
            }
        }
        let mut pulled: BTreeSet<PathBuf> = rep.pulled.drain(..).collect();
        pulled.extend(g.files(&["diff", "-z", "--name-only", &head, "HEAD"])?.iter().map(|f| d.join(f)));
        rep.pulled = pulled.into_iter().collect();

        if g.rev("HEAD").as_deref() == Some(rem.as_str()) {
            return Ok(rep);
        }
        let out = g.cmd(&["push", "--quiet", "origin", &format!("HEAD:refs/heads/{branch}")])?;
        if out.ok {
            rep.pushed = true;
            return Ok(rep);
        }
        // The other side pushed in between: fetch and merge again.
        last_err = out.err;
    }
    bail!("push kept being rejected, will retry: {}", last_err.trim())
}

fn commit_local(g: &Git, brain: &Brain) -> Result<bool> {
    g.run(&["add", "-A"])?;
    let n = g.files(&["diff", "--cached", "-z", "--name-only"])?.len();
    if n == 0 {
        return Ok(false);
    }
    let when = brain.local(brain.now()).format("%Y-%m-%d %H:%M");
    let plural = if n == 1 { "" } else { "s" };
    g.run(&["commit", "--quiet", "-m", &format!("{}: {when} ({n} file{plural})", brain.cfg.sync.device)])?;
    Ok(true)
}

/// Complete a merge git could not finish by itself (a note deleted on one
/// side and edited on the other, binary files): keep whatever is on disk,
/// i.e. the edited note, rather than lose it.
fn finish_merge(g: &Git, why: &str) -> Result<()> {
    if !g.dir.join(".git/MERGE_HEAD").exists() {
        bail!("merge failed: {}", why.trim());
    }
    for f in g.files(&["diff", "-z", "--name-only", "--diff-filter=U"])? {
        if g.dir.join(&f).exists() {
            g.run(&["add", "--", &f])?;
        } else {
            g.run(&["rm", "--quiet", "--cached", "--", &f])?;
        }
    }
    g.run(&["commit", "--quiet", "--no-edit"])?;
    Ok(())
}

/// Markdown files where both sides changed the same lines (what `union` will
/// resolve by keeping both). Checked with `git merge-file` on the three versions.
fn conflicting(g: &Git, ours: &str, theirs: &str) -> Result<Vec<String>> {
    let base = g.cmd(&["merge-base", ours, theirs])?;
    let base = base.ok.then(|| base.out.trim().to_string());
    let changed = |rev: &str| -> Result<BTreeSet<String>> {
        Ok(match &base {
            Some(b) => g.files(&["diff", "-z", "--name-only", b, rev])?,
            None => g.files(&["ls-tree", "-r", "-z", "--name-only", rev])?,
        }
        .into_iter()
        .filter(|f| f.ends_with(".md"))
        .collect())
    };
    let both: Vec<String> = changed(ours)?.intersection(&changed(theirs)?).cloned().collect();
    if both.is_empty() {
        return Ok(vec![]);
    }
    let tmp = g.dir.join(".git/sb-merge");
    std::fs::create_dir_all(&tmp)?;
    let mut out = vec![];
    for f in both {
        let show = |rev: Option<&str>| -> String {
            rev.and_then(|r| g.cmd(&["show", &format!("{r}:{f}")]).ok().filter(|o| o.ok).map(|o| o.out))
                .unwrap_or_default()
        };
        let paths = [tmp.join("ours"), tmp.join("base"), tmp.join("theirs")];
        std::fs::write(&paths[0], show(Some(ours)))?;
        std::fs::write(&paths[1], show(base.as_deref()))?;
        std::fs::write(&paths[2], show(Some(theirs)))?;
        let p: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        let r = g.cmd(&["merge-file", "-p", "-q", &p[0], &p[1], &p[2]])?;
        if r.code > 0 {
            out.push(f);
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(out)
}

struct Out {
    ok: bool,
    code: i32,
    out: String,
    err: String,
}

struct Git<'a> {
    dir: &'a Path,
    device: String,
}

fn git<'a>(dir: &'a Path, brain: &Brain) -> Git<'a> {
    Git { dir, device: brain.cfg.sync.device.clone() }
}

impl Git<'_> {
    /// Run git (no shell, no prompts, hard timeout); never fails on a non-zero exit.
    fn cmd(&self, args: &[&str]) -> Result<Out> {
        let name = format!("user.name=Second Brain ({})", self.device);
        let email = format!("user.email={}@second-brain.local", self.device);
        let mut c = Command::new("git");
        c.arg("-C").arg(self.dir);
        for kv in [name.as_str(), email.as_str(), "commit.gpgsign=false", "core.quotepath=false", "core.autocrlf=false"]
        {
            c.args(["-c", kv]);
        }
        c.args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_MERGE_AUTOEDIT", "no")
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if std::env::var_os("GIT_SSH_COMMAND").is_none() {
            c.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes -o ConnectTimeout=15");
        }
        let mut child = c.spawn().context("starting git (is it installed?)")?;
        let mut so = child.stdout.take().context("stdout")?;
        let mut se = child.stderr.take().context("stderr")?;
        let ot = std::thread::spawn(move || {
            let mut s = String::new();
            let _ = so.read_to_string(&mut s);
            s
        });
        let et = std::thread::spawn(move || {
            let mut s = String::new();
            let _ = se.read_to_string(&mut s);
            s
        });
        let deadline = Instant::now() + TIMEOUT;
        let status = loop {
            if let Some(st) = child.try_wait()? {
                break st;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                bail!("git {} timed out", args.first().unwrap_or(&""));
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        Ok(Out {
            ok: status.success(),
            code: status.code().unwrap_or(-1),
            out: ot.join().unwrap_or_default(),
            err: et.join().unwrap_or_default(),
        })
    }

    fn run(&self, args: &[&str]) -> Result<String> {
        let o = self.cmd(args)?;
        if !o.ok {
            bail!("git {}: {}", args.first().unwrap_or(&""), o.err.trim());
        }
        Ok(o.out)
    }

    fn ok(&self, args: &[&str]) -> bool {
        self.cmd(args).is_ok_and(|o| o.ok)
    }

    fn rev(&self, r: &str) -> Option<String> {
        self.cmd(&["rev-parse", "--verify", "--quiet", r]).ok().filter(|o| o.ok).map(|o| o.out.trim().to_string())
    }

    fn is_ancestor(&self, a: &str, b: &str) -> bool {
        self.ok(&["merge-base", "--is-ancestor", a, b])
    }

    fn files(&self, args: &[&str]) -> Result<Vec<String>> {
        Ok(self.run(args)?.split('\0').filter(|s| !s.is_empty()).map(String::from).collect())
    }

    fn remote_url(&self) -> Option<String> {
        self.cmd(&["config", "--get", "remote.origin.url"])
            .ok()
            .filter(|o| o.ok)
            .map(|o| o.out.trim().to_string())
            .filter(|s| !s.is_empty())
    }
}
