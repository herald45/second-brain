//! LinkedIn, read only, through the Member Data Portability API (DMA).
//!
//! The API is open to members located in the EEA and Switzerland, for their own
//! data only. It cannot post, send messages or create drafts: the code makes
//! GET requests, plus one POST, asked once at `sb account auth`, that turns on
//! the archiving of the member's activity (the changelog) for this app.
//!
//! - Snapshot (`/rest/memberSnapshotData`): the member's data by domain
//!   (`CONNECTIONS`, `INBOX`, `PROFILE`…), as lists of key/value entries.
//! - Changelog (`/rest/memberChangeLogs`): activity since the consent, for the
//!   last 28 days only, so it has to be read at least every few weeks.
//!
//! The token comes from LinkedIn's OAuth token generator (scope
//! `r_dma_portability_self_serve`), pasted once by `sb account auth <id>` (or read
//! from `SB_LINKEDIN_TOKEN`), and stored in `data/secrets/linkedin_<id>.json`
//! (mode 600). It lasts 60 days and cannot be refreshed: the member generates a
//! new one. Setup: `docs/LINKEDIN.md`.

pub mod followups;
pub mod network;

use crate::actions;
use crate::brain::Brain;
use crate::calendar;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const API: &str = "https://api.linkedin.com";
/// The only version the snapshot API accepts.
pub const VERSION: &str = "202312";
pub const SCOPE: &str = "r_dma_portability_self_serve";
/// Lifetime of a member token (LinkedIn issues no refresh token to members).
pub const TOKEN_DAYS: i64 = 60;
/// Changelog page size: LinkedIn recommends 10, allows 1 to 50.
const CHANGELOG_COUNT: usize = 50;
/// Guard against a paging loop that never ends.
const MAX_PAGES: usize = 1000;

/// Domains read by `sb linkedin probe` when none is given: those the network
/// features will need.
pub const PROBE_DOMAINS: &[&str] = &["PROFILE", "POSITIONS", "CONNECTIONS", "INBOX", "INVITATIONS"];

/// One API call; faked in tests. `path` starts with `/rest/` and holds the query.
pub trait LinkedInHttp {
    fn get(&self, path: &str) -> Result<Reply>;
    fn post(&self, path: &str, body: &Value) -> Result<Reply>;
}

/// Status and JSON body (Null when the body is not JSON).
#[derive(Debug, Clone)]
pub struct Reply {
    pub status: u16,
    pub body: Value,
}

impl Reply {
    fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// Short reason, never data.
    fn error(&self) -> String {
        let msg = self.body["message"].as_str().unwrap_or("");
        let hint = match self.status {
            401 => " (token expired or revoked: run `sb account auth <id>` again)",
            403 => {
                " (the app lacks the Member Data Portability product, or you are not located in the EEA/Switzerland)"
            }
            426 => " (API version refused by LinkedIn)",
            429 => " (rate limited: try again later)",
            _ => "",
        };
        crate::util::truncate_chars(&format!("HTTP {}: {msg}{hint}", self.status), 300)
    }
}

/// The real transport: bearer token and the version header.
pub struct Http {
    token: String,
    client: reqwest::blocking::Client,
}

impl Http {
    pub fn new(token: &str) -> Result<Self> {
        let client = reqwest::blocking::Client::builder().timeout(std::time::Duration::from_secs(60)).build()?;
        Ok(Http { token: token.trim().to_string(), client })
    }

    fn send(&self, req: reqwest::blocking::RequestBuilder) -> Result<Reply> {
        let resp = req
            .bearer_auth(&self.token)
            .header("LinkedIn-Version", VERSION)
            .header("X-Restli-Protocol-Version", "2.0.0")
            .send()
            .context("LinkedIn unreachable")?;
        let status = resp.status().as_u16();
        let text = resp.text().unwrap_or_default();
        Ok(Reply { status, body: serde_json::from_str(&text).unwrap_or(Value::Null) })
    }
}

impl LinkedInHttp for Http {
    fn get(&self, path: &str) -> Result<Reply> {
        self.send(self.client.get(format!("{API}{path}")))
    }
    fn post(&self, path: &str, body: &Value) -> Result<Reply> {
        self.send(self.client.post(format!("{API}{path}")).json(body))
    }
}

/// Stored token of a LinkedIn account.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Token {
    pub access_token: String,
    /// Seconds since the epoch; estimated from the day it was pasted.
    pub expires_at: i64,
}

impl Token {
    /// Whole days left (negative: expired).
    pub fn days_left(&self, now: i64) -> i64 {
        (self.expires_at - now).div_euclid(86_400)
    }
}

pub fn token_path(brain: &Brain, id: &str) -> std::path::PathBuf {
    brain.secrets_dir().join(format!("linkedin_{id}.json"))
}

/// Stored token; None when the account was never authorized.
pub fn token(brain: &Brain, id: &str) -> Result<Option<Token>> {
    let path = token_path(brain, id);
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    Ok(Some(serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?))
}

/// Client of a connected account, refused once the token has expired.
pub fn connect(brain: &Brain, id: &str) -> Result<Http> {
    let t = token(brain, id)?.with_context(|| format!("account '{id}' is not connected: sb account auth {id}"))?;
    if t.days_left(brain.now().timestamp()) < 0 {
        bail!("the LinkedIn token of '{id}' has expired: generate a new one and run `sb account auth {id}`");
    }
    Http::new(&t.access_token)
}

/// Is the changelog archived for this member and app?
pub fn archiving_on(api: &dyn LinkedInHttp) -> Result<bool> {
    let r = api.get("/rest/memberAuthorizations?q=memberAndApplication")?;
    if !r.ok() {
        bail!("checking the token failed: {}", r.error());
    }
    Ok(r.body["elements"].as_array().is_some_and(|els| {
        els.iter().any(|e| {
            e["memberComplianceScopes"].as_array().is_some_and(|s| s.iter().any(|x| x.as_str() == Some("DMA")))
        })
    }))
}

/// Turn on the archiving of the member's activity (the only write of this module).
pub fn enable_archiving(api: &dyn LinkedInHttp) -> Result<()> {
    let r = api.post("/rest/memberAuthorizations", &json!({}))?;
    if !r.ok() {
        bail!("turning on the changelog failed: {}", r.error());
    }
    Ok(())
}

/// Paste and check a token, store it, and offer to turn on the changelog.
pub fn authorize(brain: &Brain, id: &str) -> Result<()> {
    let token = match std::env::var("SB_LINKEDIN_TOKEN") {
        Ok(t) if !t.trim().is_empty() => t,
        _ => {
            println!(
                "Generate a token with LinkedIn's OAuth token generator (setup: docs/LINKEDIN.md):\n  \
                 https://www.linkedin.com/developers/tools/oauth\n\
                 select your app and the scope {SCOPE}, sign in, click 'Allow', then paste the token.\n\
                 Read only: the app cannot post, send messages or create drafts on LinkedIn."
            );
            calendar::prompt("LinkedIn access token: ")?
        }
    };
    let token = token.trim().to_string();
    if token.is_empty() || token.chars().any(char::is_whitespace) {
        bail!("not a token");
    }
    let api = Http::new(&token)?;
    let on = archiving_on(&api)?;
    let t = Token { access_token: token, expires_at: brain.now().timestamp() + TOKEN_DAYS * 86_400 };
    calendar::write_secret(&token_path(brain, id), &serde_json::to_string(&t)?)?;
    actions::log(&brain.conn, "user", "account_auth", &format!("account {id} authorized"), None)?;
    println!("Account '{id}' connected to LinkedIn. Token stored in {} (mode 600).", token_path(brain, id).display());
    println!("It lasts {TOKEN_DAYS} days; generate a new one then (`sb account list` shows the days left).");
    if on {
        println!("Your activity is archived for this app (changelog on).");
        return Ok(());
    }
    println!(
        "\nLinkedIn keeps your new activity (messages, invitations…) for this app only once you ask for it.\n\
         Without it, only the snapshot can be read (slower, no incremental reading)."
    );
    let yes = calendar::prompt("Turn on the archiving of your activity now? [y/N] ")?;
    if matches!(yes.to_lowercase().as_str(), "y" | "yes" | "o" | "oui") {
        enable_archiving(&api)?;
        actions::log(&brain.conn, "user", "linkedin_archiving", &format!("changelog turned on for {id}"), None)?;
        println!("Changelog on: activity from now on will be readable for 28 days.");
    } else {
        println!("Changelog left off. Run `sb account auth {id}` again to turn it on.");
    }
    Ok(())
}

/// Every entry of a snapshot domain, all pages, each once (LinkedIn's pages overlap:
/// the same entry can come back on several). A domain without data is empty.
pub fn snapshot(api: &dyn LinkedInHttp, domain: &str) -> Result<Vec<Value>> {
    let mut seen = BTreeSet::new();
    Ok(snapshot_pages(api, domain)?.into_iter().filter(|e| seen.insert(e.to_string())).collect())
}

fn snapshot_pages(api: &dyn LinkedInHttp, domain: &str) -> Result<Vec<Value>> {
    if domain.is_empty() || !domain.chars().all(|c| c.is_ascii_uppercase() || c == '_') {
        bail!("not a snapshot domain: {domain}");
    }
    let mut out = vec![];
    let mut start = 0usize;
    for _ in 0..MAX_PAGES {
        let r = api.get(&format!("/rest/memberSnapshotData?q=criteria&domain={domain}&start={start}"))?;
        if r.status == 404 {
            break; // "No data found for this memberId": past the last page
        }
        if !r.ok() {
            bail!("snapshot {domain}: {}", r.error());
        }
        let els = r.body["elements"].as_array().cloned().unwrap_or_default();
        if els.is_empty() {
            break;
        }
        let before = out.len();
        for e in &els {
            if let Some(d) = e["snapshotData"].as_array() {
                out.extend(d.iter().cloned());
            }
        }
        let has_next =
            r.body["paging"]["links"].as_array().is_some_and(|l| l.iter().any(|x| x["rel"].as_str() == Some("next")));
        if !has_next || out.len() == before {
            break;
        }
        start += els.len();
    }
    Ok(out)
}

/// Changelog events processed since `start_ms` (inclusive), all pages, oldest first.
pub fn changelog(api: &dyn LinkedInHttp, start_ms: i64) -> Result<Vec<Value>> {
    let mut out: Vec<Value> = vec![];
    let mut since = start_ms;
    let mut seen = BTreeSet::new();
    for _ in 0..MAX_PAGES {
        let r = api
            .get(&format!("/rest/memberChangeLogs?q=memberAndApplication&startTime={since}&count={CHANGELOG_COUNT}"))?;
        if !r.ok() {
            bail!("changelog: {}", r.error());
        }
        let els = r.body["elements"].as_array().cloned().unwrap_or_default();
        let full = els.len() >= CHANGELOG_COUNT;
        let mut fresh = 0;
        for e in els {
            let key = e["id"].to_string();
            if seen.insert(key) {
                since = since.max(e["processedAt"].as_i64().unwrap_or(since));
                out.push(e);
                fresh += 1;
            }
        }
        // A short page is the last one; startTime is inclusive, so a full page
        // bringing nothing new (events sharing one millisecond) ends it too.
        if !full || fresh == 0 {
            break;
        }
    }
    out.sort_by_key(|e| e["processedAt"].as_i64().unwrap_or(0));
    Ok(out)
}

/// What a domain holds, without any value: number of entries and field names.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DomainShape {
    pub domain: String,
    pub entries: usize,
    pub fields: Vec<String>,
    /// Formats of a few fields, with every private part masked (see [`FORMAT_FIELDS`]).
    pub formats: Vec<(String, Vec<String>)>,
    /// Short reason when the domain could not be read.
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Probe {
    pub archiving: Option<bool>,
    pub domains: Vec<DomainShape>,
    /// Changelog events of the last 28 days by resource name (None: not readable).
    pub changelog: Option<BTreeMap<String, usize>>,
    pub changelog_error: Option<String>,
}

/// How a field's values are shown by the probe: dates with digits masked, short
/// enumerations as they are, lists with every word masked (only separators remain).
#[derive(Clone, Copy)]
enum Mask {
    Digits,
    Keep,
    Words,
}

const FORMAT_FIELDS: &[(&str, Mask)] = &[
    ("DATE", Mask::Digits),
    ("Connected On", Mask::Digits),
    ("Sent At", Mask::Digits),
    ("Started On", Mask::Digits),
    ("FOLDER", Mask::Keep),
    ("Direction", Mask::Keep),
    ("TO", Mask::Words),
    ("RECIPIENT PROFILE URLS", Mask::Words),
];

fn mask(v: &str, m: Mask) -> String {
    match m {
        Mask::Keep => crate::util::truncate_chars(v, 24),
        Mask::Digits => v.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect(),
        Mask::Words => {
            let mut out = String::new();
            for c in v.chars() {
                if c.is_alphanumeric() || "-_%.'".contains(c) {
                    if !out.ends_with('x') {
                        out.push('x');
                    }
                } else {
                    out.push(c);
                }
            }
            out
        }
    }
}

fn shape(domain: &str, entries: &[Value]) -> DomainShape {
    let fields: BTreeSet<String> =
        entries.iter().filter_map(Value::as_object).flat_map(|o| o.keys().cloned()).collect();
    let mut formats = vec![];
    for (f, m) in FORMAT_FIELDS {
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        for e in entries {
            if let Some(v) = e[*f].as_str() {
                *seen.entry(mask(v, *m)).or_insert(0) += 1;
            }
        }
        if !seen.is_empty() {
            let mut top: Vec<(String, usize)> = seen.into_iter().collect();
            top.sort_by(|a, b| b.1.cmp(&a.1));
            formats.push((f.to_string(), top.into_iter().take(6).map(|(k, n)| format!("\"{k}\" ×{n}")).collect()));
        }
    }
    DomainShape {
        domain: domain.into(),
        entries: entries.len(),
        fields: fields.into_iter().collect(),
        formats,
        error: None,
    }
}

/// Read the domains and the changelog and keep only their shape: nothing read is
/// stored or printed, so it is safe to run before any feature is built.
pub fn probe(api: &dyn LinkedInHttp, domains: &[&str], now_ms: i64) -> Probe {
    let mut p = Probe { archiving: archiving_on(api).ok(), ..Default::default() };
    for d in domains {
        p.domains.push(match snapshot(api, d) {
            Ok(entries) => shape(d, &entries),
            Err(e) => DomainShape { domain: d.to_string(), error: Some(format!("{e:#}")), ..Default::default() },
        });
    }
    match changelog(api, now_ms - 28 * 86_400_000) {
        Ok(evs) => {
            let mut by = BTreeMap::new();
            for e in &evs {
                *by.entry(e["resourceName"].as_str().unwrap_or("?").to_string()).or_insert(0) += 1;
            }
            p.changelog = Some(by);
        }
        Err(e) => p.changelog_error = Some(format!("{e:#}")),
    }
    p
}

impl Probe {
    pub fn lines(&self) -> Vec<String> {
        let mut out = vec![match self.archiving {
            Some(true) => "changelog: on".to_string(),
            Some(false) => "changelog: off (turn it on with `sb account auth <id>`)".to_string(),
            None => "changelog: unknown".to_string(),
        }];
        for d in &self.domains {
            out.push(match &d.error {
                Some(e) => format!("{:<12} error: {e}", d.domain),
                None if d.entries == 0 => format!("{:<12} empty", d.domain),
                None => format!("{:<12} {} entries · fields: {}", d.domain, d.entries, d.fields.join(", ")),
            });
            for (f, shapes) in &d.formats {
                out.push(format!("{:<12}   {f}: {}", "", shapes.join(", ")));
            }
        }
        match (&self.changelog, &self.changelog_error) {
            (Some(by), _) if by.is_empty() => out.push("changelog (28 days): no event".into()),
            (Some(by), _) => {
                let parts: Vec<String> = by.iter().map(|(k, n)| format!("{k} {n}")).collect();
                out.push(format!("changelog (28 days): {}", parts.join(", ")));
            }
            (None, Some(e)) => out.push(format!("changelog (28 days): error: {e}")),
            (None, None) => {}
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// Answers by path prefix; records every call. All data is fictitious.
    #[derive(Default)]
    struct Fake {
        routes: Vec<(String, Reply)>,
        calls: RefCell<Vec<String>>,
    }

    impl Fake {
        fn on(mut self, path: &str, status: u16, body: Value) -> Self {
            self.routes.push((path.into(), Reply { status, body }));
            self
        }
    }

    impl LinkedInHttp for Fake {
        fn get(&self, path: &str) -> Result<Reply> {
            self.calls.borrow_mut().push(format!("GET {path}"));
            Ok(self
                .routes
                .iter()
                .find(|(p, _)| path.starts_with(p.as_str()))
                .map(|(_, r)| r.clone())
                .unwrap_or(Reply { status: 404, body: json!({"message": "No data found for this memberId"}) }))
        }
        fn post(&self, path: &str, _body: &Value) -> Result<Reply> {
            self.calls.borrow_mut().push(format!("POST {path}"));
            Ok(Reply { status: 201, body: Value::Null })
        }
    }

    fn page(domain: &str, entries: Value, next: bool) -> Value {
        let links = if next { json!([{"rel": "next", "type": "application/json", "href": "/x"}]) } else { json!([]) };
        json!({"paging": {"start": 0, "count": 10, "links": links},
               "elements": [{"snapshotDomain": domain, "snapshotData": entries}]})
    }

    #[test]
    fn snapshot_follows_pages_until_no_data() {
        let api = Fake::default()
            .on(
                "/rest/memberSnapshotData?q=criteria&domain=CONNECTIONS&start=0",
                200,
                page("CONNECTIONS", json!([{"First Name": "Alex"}, {"First Name": "Sam"}]), true),
            )
            .on(
                "/rest/memberSnapshotData?q=criteria&domain=CONNECTIONS&start=1",
                200,
                page("CONNECTIONS", json!([{"First Name": "Lou", "Company": "Example"}]), true),
            );
        let got = snapshot(&api, "CONNECTIONS").unwrap();
        assert_eq!(got.len(), 3);
        assert_eq!(api.calls.borrow().len(), 3, "stops at the 404 after the last page");
    }

    #[test]
    fn snapshot_keeps_each_entry_once_across_overlapping_pages() {
        let api = Fake::default()
            .on(
                "/rest/memberSnapshotData?q=criteria&domain=CONNECTIONS&start=0",
                200,
                page("CONNECTIONS", json!([{"URL": "a"}, {"URL": "b"}]), true),
            )
            .on(
                "/rest/memberSnapshotData?q=criteria&domain=CONNECTIONS&start=1",
                200,
                page("CONNECTIONS", json!([{"URL": "b"}, {"URL": "a"}, {"URL": "c"}]), false),
            );
        assert_eq!(snapshot(&api, "CONNECTIONS").unwrap().len(), 3);
    }

    #[test]
    fn snapshot_stops_without_next_link_and_rejects_odd_domains() {
        let api = Fake::default().on(
            "/rest/memberSnapshotData?q=criteria&domain=PROFILE",
            200,
            page("PROFILE", json!([{"Headline": "Student"}]), false),
        );
        assert_eq!(snapshot(&api, "PROFILE").unwrap().len(), 1);
        assert_eq!(api.calls.borrow().len(), 1);
        assert!(snapshot(&api, "PROFILE&start=9").is_err());
        assert!(snapshot(&api, "").is_err());
    }

    #[test]
    fn snapshot_reports_access_errors_without_data() {
        let api = Fake::default().on("/rest/memberSnapshotData", 403, json!({"message": "Not enough permissions"}));
        let e = format!("{:#}", snapshot(&api, "INBOX").unwrap_err());
        assert!(e.contains("403") && e.contains("Member Data Portability"), "{e}");
    }

    #[test]
    fn changelog_sorts_and_stops_on_short_page() {
        let ev = |id: i64, at: i64, res: &str| json!({"id": id, "processedAt": at, "resourceName": res});
        let api = Fake::default().on(
            "/rest/memberChangeLogs",
            200,
            json!({"elements": [ev(2, 2000, "messages"), ev(1, 1000, "invitations")]}),
        );
        let got = changelog(&api, 500).unwrap();
        assert_eq!(got.iter().map(|e| e["id"].as_i64().unwrap()).collect::<Vec<_>>(), vec![1, 2]);
        let calls = api.calls.borrow();
        assert_eq!(calls.len(), 1);
        assert!(calls[0].contains("startTime=500&count=50"));
    }

    #[test]
    fn changelog_full_pages_move_start_time_until_nothing_new() {
        // The fake always returns the same full page: the second call brings nothing new.
        let els: Vec<Value> = (0..CHANGELOG_COUNT as i64).map(|i| json!({"id": i, "processedAt": 100 + i})).collect();
        let api = Fake::default().on("/rest/memberChangeLogs", 200, json!({ "elements": els }));
        assert_eq!(changelog(&api, 0).unwrap().len(), CHANGELOG_COUNT);
        let calls = api.calls.borrow();
        assert_eq!(calls.len(), 2);
        assert!(calls[1].contains(&format!("startTime={}", 100 + CHANGELOG_COUNT - 1)));
    }

    #[test]
    fn probe_keeps_only_counts_and_field_names() {
        let api = Fake::default()
            .on(
                "/rest/memberAuthorizations",
                200,
                json!({"elements": [{"memberComplianceScopes": ["DMA"], "regulatedAt": 1}]}),
            )
            .on(
                "/rest/memberSnapshotData?q=criteria&domain=INBOX",
                200,
                page("INBOX", json!([{"FROM": "Alex Example", "CONTENT": "secret words"}]), false),
            )
            .on(
                "/rest/memberChangeLogs",
                200,
                json!({"elements": [{"id": 1, "processedAt": 10, "resourceName": "messages",
                                     "activity": {"content": "secret words"}}]}),
            );
        let p = probe(&api, &["INBOX", "SKILLS"], 1_000_000_000_000);
        assert_eq!(p.archiving, Some(true));
        assert_eq!(p.domains[0].entries, 1);
        assert_eq!(p.domains[0].fields, vec!["CONTENT", "FROM"]);
        assert_eq!(p.domains[1].entries, 0);
        let text = p.lines().join("\n");
        assert!(text.contains("messages 1") && text.contains("SKILLS       empty"), "{text}");
        assert!(!text.contains("secret") && !text.contains("Alex"), "no value printed: {text}");
    }

    #[test]
    fn formats_mask_private_parts() {
        assert_eq!(mask("2024-05-10 14:32:11 UTC", Mask::Digits), "0000-00-00 00:00:00 UTC");
        assert_eq!(mask("Alex Example, Sam O'Neil", Mask::Words), "x x, x x");
        assert_eq!(mask("https://www.linkedin.com/in/alex-ex", Mask::Words), "x://x/x/x");
        let s = shape("INBOX", &[json!({"TO": "Alex Example", "DATE": "2024-05-10", "FOLDER": "INBOX"})]);
        let text = format!("{:?}", s.formats);
        assert!(text.contains("0000-00-00") && text.contains("INBOX") && !text.contains("Alex"), "{text}");
    }

    #[test]
    fn archiving_off_when_no_dma_scope() {
        let api = Fake::default().on("/rest/memberAuthorizations", 200, json!({"elements": []}));
        assert!(!archiving_on(&api).unwrap());
        enable_archiving(&api).unwrap();
        assert_eq!(api.calls.borrow().last().unwrap(), "POST /rest/memberAuthorizations");
    }

    #[test]
    fn days_left_counts_down() {
        let t = Token { access_token: "x".into(), expires_at: 10 * 86_400 };
        assert_eq!(t.days_left(0), 10);
        assert_eq!(t.days_left(10 * 86_400 + 1), -1);
    }
}
