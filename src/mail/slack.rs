//! Slack, read only, behind the same `MailApi` as Gmail: each top-level message
//! of a conversation the user is in becomes one "mail" (its thread replies are
//! read with it), so sorting, the model pass, suggestions and calendar proposals
//! work unchanged. Only reading methods of the Web API are called: the code
//! cannot post, edit, delete or react.
//!
//! A user token (`xoxp-…`) is needed, with the scopes `channels:history`,
//! `groups:history`, `im:history`, `mpim:history`, `channels:read`,
//! `groups:read`, `im:read`, `mpim:read`, `users:read` and `users:read.email`.
//!
//! Ids are `<channel>:<ts>`. The checkpoint is a Slack timestamp (seconds since
//! the epoch): `history(start)` lists messages posted after it. Replies posted
//! later in an already read thread are not picked up again.

use super::gmail::{History, MailApi, MailError, Meta};
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashMap;

const API: &str = "https://slack.com/api";
/// The first sync reads at most this many days, whatever `mail.bootstrap_days` says:
/// older chat rarely matters and would only cost model calls.
pub const MAX_BOOTSTRAP_DAYS: i64 = 7;
/// Top-level messages shorter than this, with no replies ("ok", "merci"), are skipped.
const MIN_WORDS: usize = 4;
/// Message subtypes that carry no content (joins, topic changes…).
const SKIP_SUBTYPES: &[&str] = &[
    "channel_join",
    "channel_leave",
    "channel_topic",
    "channel_purpose",
    "channel_name",
    "channel_archive",
    "channel_unarchive",
    "group_join",
    "group_leave",
    "pinned_item",
    "bot_message",
    "bot_add",
    "bot_remove",
];
pub const LABEL: &str = "SLACK";

/// One Web API call (GET with query parameters); faked in tests.
pub trait SlackHttp {
    fn call(&self, method: &str, params: &[(&str, &str)]) -> Result<Value>;
}

/// The real transport: bearer token, one retry on rate limiting.
pub struct Http {
    pub token: String,
    pub client: reqwest::blocking::Client,
}

impl Http {
    pub fn new(token: &str) -> Result<Self> {
        let client = reqwest::blocking::Client::builder().timeout(std::time::Duration::from_secs(30)).build()?;
        Ok(Http { token: token.trim().to_string(), client })
    }
}

impl SlackHttp for Http {
    fn call(&self, method: &str, params: &[(&str, &str)]) -> Result<Value> {
        for attempt in 0..2 {
            let resp = self
                .client
                .get(format!("{API}/{method}"))
                .query(params)
                .bearer_auth(&self.token)
                .send()
                .with_context(|| format!("Slack {method} (network?)"))?;
            if resp.status().as_u16() == 429 && attempt == 0 {
                let wait = resp
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(5)
                    .min(60);
                std::thread::sleep(std::time::Duration::from_secs(wait));
                continue;
            }
            let v: Value = resp.json().with_context(|| format!("Slack {method}: unreadable answer"))?;
            if v["ok"].as_bool() != Some(true) {
                bail!("Slack {method}: {}", v["error"].as_str().unwrap_or("unknown error"));
            }
            return Ok(v);
        }
        bail!("Slack {method}: rate limited")
    }
}

#[derive(Debug, Clone, Default)]
struct Channel {
    id: String,
    /// `#name`, `DM Name` or `Groupe a, b`.
    label: String,
    /// Raw name used by the allow / ignore lists (`pôle-dsi`; DMs: the person's name).
    name: String,
}

#[derive(Debug, Clone, Default)]
struct Person {
    name: String,
    email: String,
}

/// Which conversations to read: names without `#`, case and accents ignored.
#[derive(Debug, Clone, Default)]
pub struct Filter {
    /// Empty: every conversation the user is in.
    pub channels: Vec<String>,
    pub ignore_channels: Vec<String>,
}

impl Filter {
    fn keeps(&self, name: &str) -> bool {
        let n = norm(name);
        let listed = |l: &[String]| l.iter().any(|c| norm(c) == n);
        (self.channels.is_empty() || listed(&self.channels)) && !listed(&self.ignore_channels)
    }
}

fn norm(s: &str) -> String {
    crate::gcal_admin::fold(s.trim().trim_start_matches('#'))
}

pub struct Slack<H: SlackHttp> {
    pub http: H,
    pub filter: Filter,
    /// Unix seconds now (injected so tests are deterministic).
    pub now: Box<dyn Fn() -> f64>,
    me: RefCell<Option<String>>,
    channels: RefCell<Option<Vec<Channel>>>,
    people: RefCell<HashMap<String, Person>>,
    /// Messages seen while listing, keyed by id (avoids a second request in `metadata`).
    seen: RefCell<HashMap<String, Value>>,
}

impl Slack<Http> {
    pub fn connect(token: &str, filter: Filter) -> Result<Self> {
        Ok(Slack::new(Http::new(token)?, filter, Box::new(|| chrono::Utc::now().timestamp() as f64)))
    }
}

impl<H: SlackHttp> Slack<H> {
    pub fn new(http: H, filter: Filter, now: Box<dyn Fn() -> f64>) -> Self {
        Slack {
            http,
            filter,
            now,
            me: RefCell::new(None),
            channels: RefCell::new(None),
            people: RefCell::new(HashMap::new()),
            seen: RefCell::new(HashMap::new()),
        }
    }

    /// The user's own Slack id (messages from it are "sent").
    fn me(&self) -> Result<String> {
        if let Some(m) = self.me.borrow().clone() {
            return Ok(m);
        }
        let v = self.http.call("auth.test", &[])?;
        let id = v["user_id"].as_str().unwrap_or_default().to_string();
        *self.me.borrow_mut() = Some(id.clone());
        Ok(id)
    }

    fn person(&self, id: &str) -> Person {
        if id.is_empty() {
            return Person::default();
        }
        if let Some(p) = self.people.borrow().get(id) {
            return p.clone();
        }
        let p = match self.http.call("users.info", &[("user", id)]) {
            Ok(v) => {
                let u = &v["user"];
                let prof = &u["profile"];
                let name = [&prof["display_name"], &prof["real_name"], &u["real_name"], &u["name"]]
                    .iter()
                    .filter_map(|x| x.as_str())
                    .find(|s| !s.trim().is_empty())
                    .unwrap_or(id)
                    .to_string();
                Person { name, email: prof["email"].as_str().unwrap_or_default().to_string() }
            }
            Err(_) => Person { name: id.to_string(), email: String::new() },
        };
        self.people.borrow_mut().insert(id.to_string(), p.clone());
        p
    }

    fn channels(&self) -> Result<Vec<Channel>> {
        if let Some(c) = self.channels.borrow().clone() {
            return Ok(c);
        }
        let mut out = vec![];
        let mut cursor = String::new();
        loop {
            let mut p = vec![
                ("types", "public_channel,private_channel,mpim,im"),
                ("exclude_archived", "true"),
                ("limit", "200"),
            ];
            if !cursor.is_empty() {
                p.push(("cursor", cursor.as_str()));
            }
            let v = self.http.call("users.conversations", &p)?;
            for c in v["channels"].as_array().into_iter().flatten() {
                let id = c["id"].as_str().unwrap_or_default().to_string();
                if id.is_empty() {
                    continue;
                }
                let (label, name) = if c["is_im"].as_bool() == Some(true) {
                    let who = self.person(c["user"].as_str().unwrap_or_default()).name;
                    (format!("DM {who}"), who)
                } else if c["is_mpim"].as_bool() == Some(true) {
                    let n = c["name"].as_str().unwrap_or_default().to_string();
                    (format!("Groupe {}", n.trim_start_matches("mpdm-").trim_end_matches("-1")), n)
                } else {
                    let n = c["name"].as_str().unwrap_or_default().to_string();
                    (format!("#{n}"), n)
                };
                if self.filter.keeps(&name) {
                    out.push(Channel { id, label, name });
                }
            }
            match v["response_metadata"]["next_cursor"].as_str() {
                Some(c) if !c.is_empty() => cursor = c.to_string(),
                _ => break,
            }
        }
        *self.channels.borrow_mut() = Some(out.clone());
        Ok(out)
    }

    fn channel(&self, id: &str) -> Channel {
        self.channels.borrow().as_ref().and_then(|cs| cs.iter().find(|c| c.id == id).cloned()).unwrap_or(Channel {
            id: id.into(),
            label: id.into(),
            name: id.into(),
        })
    }

    /// Ids of the worth-reading top-level messages posted after `oldest` (unix seconds).
    fn list_since(&self, oldest: f64) -> Result<Vec<String>> {
        let oldest_s = format!("{oldest:.6}");
        let mut out = vec![];
        for ch in self.channels()? {
            let mut cursor = String::new();
            loop {
                let mut p = vec![("channel", ch.id.as_str()), ("oldest", oldest_s.as_str()), ("limit", "200")];
                if !cursor.is_empty() {
                    p.push(("cursor", cursor.as_str()));
                }
                let v = self.http.call("conversations.history", &p)?;
                for m in v["messages"].as_array().into_iter().flatten() {
                    if !worth_reading(m) {
                        continue;
                    }
                    let Some(ts) = m["ts"].as_str() else { continue };
                    let id = format!("{}:{ts}", ch.id);
                    self.seen.borrow_mut().insert(id.clone(), m.clone());
                    out.push(id);
                }
                match v["response_metadata"]["next_cursor"].as_str() {
                    Some(c) if !c.is_empty() && v["has_more"].as_bool() == Some(true) => cursor = c.to_string(),
                    _ => break,
                }
            }
        }
        Ok(out)
    }

    fn message(&self, id: &str) -> Result<Option<Value>> {
        if let Some(m) = self.seen.borrow().get(id) {
            return Ok(Some(m.clone()));
        }
        let (ch, ts) = split_id(id)?;
        let v = self.http.call(
            "conversations.history",
            &[("channel", ch), ("oldest", ts), ("latest", ts), ("inclusive", "true"), ("limit", "1")],
        )?;
        Ok(v["messages"].as_array().and_then(|a| a.first()).cloned())
    }

    /// Slack markup to plain text: mentions, channel links and links with labels.
    fn plain(&self, text: &str) -> String {
        let mut out = String::new();
        let mut rest = text;
        while let Some(start) = rest.find('<') {
            out.push_str(&rest[..start]);
            let after = &rest[start + 1..];
            let Some(end) = after.find('>') else {
                out.push_str(&rest[start..]);
                rest = "";
                break;
            };
            let inner = &after[..end];
            let (target, label) = inner.split_once('|').map_or((inner, None), |(t, l)| (t, Some(l)));
            let shown = if let Some(u) = target.strip_prefix('@') {
                format!("@{}", label.map(String::from).unwrap_or_else(|| self.person(u).name))
            } else if let Some(c) = target.strip_prefix('#') {
                format!("#{}", label.map(String::from).unwrap_or_else(|| self.channel(c).name))
            } else if let Some(s) = target.strip_prefix('!') {
                format!("@{}", s.split('^').next().unwrap_or(s))
            } else {
                label.map(String::from).unwrap_or_else(|| target.to_string())
            };
            out.push_str(&shown);
            rest = &after[end + 1..];
        }
        out.push_str(rest);
        out.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
    }
}

fn split_id(id: &str) -> Result<(&str, &str)> {
    id.split_once(':').with_context(|| format!("not a Slack message id: {id}"))
}

fn worth_reading(m: &Value) -> bool {
    if m["subtype"].as_str().is_some_and(|st| SKIP_SUBTYPES.contains(&st)) {
        return false;
    }
    if m["bot_id"].is_string() && m["user"].as_str().is_none() {
        return false;
    }
    // A reply shown in the channel ("also send to channel") is read with its thread.
    if let (Some(ts), Some(th)) = (m["ts"].as_str(), m["thread_ts"].as_str())
        && ts != th
    {
        return false;
    }
    let words = m["text"].as_str().unwrap_or_default().split_whitespace().count();
    words >= MIN_WORDS || m["reply_count"].as_u64().unwrap_or(0) > 0 || m["files"].is_array()
}

/// Days asked by a Gmail-style query the mail module sends (`newer_than:60d`, `after:<unix>`).
fn oldest_from_query(query: &str, now: f64) -> f64 {
    let floor = now - (MAX_BOOTSTRAP_DAYS * 86_400) as f64;
    if let Some(d) = query.strip_prefix("newer_than:").and_then(|d| d.trim_end_matches('d').parse::<i64>().ok()) {
        return (now - (d * 86_400) as f64).max(floor);
    }
    if let Some(t) = query.strip_prefix("after:").and_then(|t| t.parse::<f64>().ok()) {
        return t.max(floor);
    }
    floor
}

impl<H: SlackHttp> MailApi for Slack<H> {
    fn source(&self) -> &'static str {
        super::SOURCE_SLACK
    }

    fn history_id(&self) -> Result<String> {
        Ok(format!("{:.6}", (self.now)()))
    }

    fn search(&self, query: &str) -> Result<Vec<String>> {
        self.list_since(oldest_from_query(query, (self.now)()))
    }

    fn history(&self, start: &str) -> Result<History, MailError> {
        let now = (self.now)();
        let oldest: f64 = start.parse().map_err(|_| MailError::HistoryExpired)?;
        // A checkpoint older than the bootstrap window is treated like an expired one.
        if oldest < now - (MAX_BOOTSTRAP_DAYS * 86_400) as f64 {
            return Err(MailError::HistoryExpired);
        }
        let added = self.list_since(oldest)?;
        Ok(History { added, history_id: format!("{now:.6}") })
    }

    fn metadata(&self, id: &str) -> Result<Option<Meta>> {
        let Some(m) = self.message(id)? else { return Ok(None) };
        let (ch_id, ts) = split_id(id)?;
        if self.channels.borrow().is_none() {
            self.channels()?;
        }
        let ch = self.channel(ch_id);
        let author = self.person(m["user"].as_str().unwrap_or_default());
        let from =
            if author.email.is_empty() { author.name.clone() } else { format!("{} <{}>", author.name, author.email) };
        let mut labels = vec![LABEL.to_string()];
        if m["user"].as_str() == Some(self.me()?.as_str()) {
            labels.push("SENT".into());
        }
        let text = self.plain(m["text"].as_str().unwrap_or_default());
        let first_line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or_default();
        let ms = (ts.parse::<f64>().unwrap_or(0.0) * 1000.0) as i64;
        Ok(Some(Meta {
            id: id.to_string(),
            thread_id: format!("{ch_id}:{}", m["thread_ts"].as_str().unwrap_or(ts)),
            from,
            to: ch.label.clone(),
            subject: crate::util::truncate_chars(
                if first_line.trim().is_empty() { &ch.label } else { first_line.trim() },
                200,
            ),
            internal_ms: ms,
            labels,
            snippet: crate::util::truncate_chars(&text, 300),
            cc: String::new(),
            delivered_to: vec![],
            list_id: format!("slack:{}", ch.name),
            bulk: false,
        }))
    }

    fn body(&self, id: &str) -> Result<String> {
        let (ch, ts) = split_id(id)?;
        let Some(m) = self.message(id)? else { return Ok(String::new()) };
        let author = self.person(m["user"].as_str().unwrap_or_default()).name;
        let mut out = format!("{author}: {}", self.plain(m["text"].as_str().unwrap_or_default()));
        if m["reply_count"].as_u64().unwrap_or(0) > 0 {
            let v = self.http.call("conversations.replies", &[("channel", ch), ("ts", ts), ("limit", "100")])?;
            for r in v["messages"].as_array().into_iter().flatten().skip(1) {
                let who = self.person(r["user"].as_str().unwrap_or_default()).name;
                out.push_str(&format!("\n{who}: {}", self.plain(r["text"].as_str().unwrap_or_default())));
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Fake;

    impl SlackHttp for Fake {
        fn call(&self, method: &str, params: &[(&str, &str)]) -> Result<Value> {
            let p: HashMap<&str, &str> = params.iter().copied().collect();
            Ok(match method {
                "auth.test" => json!({"ok": true, "user_id": "UME"}),
                "users.info" => match p["user"] {
                    "UK" => {
                        json!({"ok": true, "user": {"profile": {"display_name": "Camille", "email": "k@club.example"}}})
                    }
                    _ => json!({"ok": true, "user": {"name": "me", "profile": {"real_name": "Hérald"}}}),
                },
                "users.conversations" => json!({"ok": true, "channels": [
                    {"id": "C1", "name": "pôle-dsi"},
                    {"id": "C2", "name": "2_chill"},
                    {"id": "D1", "is_im": true, "user": "UK"}
                ]}),
                "conversations.history" => {
                    let oldest: f64 = p.get("oldest").and_then(|o| o.parse().ok()).unwrap_or(0.0);
                    let mut v = match p["channel"] {
                        "C1" => json!({"ok": true, "messages": [
                            {"ts": "1765100000.000100", "user": "UK", "text": "Réu de pôle lundi à 18h30 au local <@UME>", "reply_count": 1},
                            {"ts": "1765100100.000100", "user": "UK", "text": "ok"},
                            {"ts": "1765100200.000100", "subtype": "channel_join", "user": "UK", "text": "a rejoint le canal"}
                        ]}),
                        "D1" => json!({"ok": true, "messages": [
                            {"ts": "1765100300.000100", "user": "UME", "text": "Je serai là à 19h demain soir"}
                        ]}),
                        _ => json!({"ok": true, "messages": []}),
                    };
                    let keep: Vec<Value> = v["messages"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|m| m["ts"].as_str().and_then(|t| t.parse::<f64>().ok()).unwrap_or(0.0) >= oldest)
                        .cloned()
                        .collect();
                    v["messages"] = Value::Array(keep);
                    v
                }
                "conversations.replies" => json!({"ok": true, "messages": [
                    {"ts": "1765100000.000100", "user": "UK", "text": "parent"},
                    {"ts": "1765100050.000100", "user": "UME", "text": "Je viens, <#C1|pôle-dsi>"}
                ]}),
                _ => bail!("unexpected {method}"),
            })
        }
    }

    fn slack(filter: Filter) -> Slack<Fake> {
        Slack::new(Fake, filter, Box::new(|| 1_765_200_000.0))
    }

    #[test]
    fn lists_worth_reading_messages_of_kept_channels() {
        let s = slack(Filter { channels: vec![], ignore_channels: vec!["#2_Chill".into()] });
        let ids = s.search("newer_than:60d").unwrap();
        assert_eq!(ids, vec!["C1:1765100000.000100".to_string(), "D1:1765100300.000100".to_string()]);
    }

    #[test]
    fn allow_list_limits_channels() {
        let s = slack(Filter { channels: vec!["pole-dsi".into()], ignore_channels: vec![] });
        assert_eq!(s.search("newer_than:3d").unwrap().len(), 1);
    }

    #[test]
    fn metadata_and_body_read_like_a_mail() {
        let s = slack(Filter::default());
        let ids = s.search("newer_than:7d").unwrap();
        let m = s.metadata(&ids[0]).unwrap().unwrap();
        assert_eq!(m.from, "Camille <k@club.example>");
        assert_eq!(m.to, "#pôle-dsi");
        assert!(m.subject.starts_with("Réu de pôle lundi"));
        assert!(m.snippet.ends_with("@Hérald"));
        assert_eq!(m.internal_ms, 1_765_100_000_000);
        assert_eq!(m.labels, vec![LABEL.to_string()]);
        let body = s.body(&ids[0]).unwrap();
        assert!(body.contains("Camille: Réu de pôle lundi à 18h30"));
        assert!(body.contains("Hérald: Je viens, #pôle-dsi"));
        let dm = s.metadata(&ids[1]).unwrap().unwrap();
        assert_eq!(dm.to, "DM Camille");
        assert!(dm.labels.contains(&"SENT".to_string()));
    }

    #[test]
    fn checkpoints_are_timestamps() {
        let s = slack(Filter::default());
        assert_eq!(s.history_id().unwrap(), "1765200000.000000");
        let h = s.history("1765100250.000000").unwrap();
        assert_eq!(h.added, vec!["D1:1765100300.000100".to_string()]);
        assert!(matches!(s.history("1700000000.0"), Err(MailError::HistoryExpired)));
        assert!(matches!(s.history("junk"), Err(MailError::HistoryExpired)));
    }

    #[test]
    fn query_window_is_capped() {
        let now = 1_000_000_000.0;
        assert_eq!(oldest_from_query("newer_than:2d", now), now - 2.0 * 86_400.0);
        assert_eq!(oldest_from_query("newer_than:60d", now), now - 7.0 * 86_400.0);
        assert_eq!(oldest_from_query("after:999999000", now), 999_999_000.0);
    }
}
