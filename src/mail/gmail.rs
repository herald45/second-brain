//! Gmail API, read only (`gmail.readonly`), with one exception: accounts with the
//! `drafts` service may create a reply draft (`create_reply_draft`, one POST to the
//! drafts endpoint). Nothing here sends, deletes or labels mail.

use crate::calendar::Google;
use anyhow::{Result, bail};
use base64::Engine;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashMap;

const API: &str = "https://gmail.googleapis.com/gmail/v1/users/me";

/// Headers and labels of one message (no body).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Meta {
    pub id: String,
    pub thread_id: String,
    pub from: String,
    pub to: String,
    pub subject: String,
    /// Milliseconds since the epoch (Gmail `internalDate`).
    pub internal_ms: i64,
    pub labels: Vec<String>,
    pub snippet: String,
    pub cc: String,
    /// `Delivered-To` and `X-Original-To` values (shows mail forwarded from another box).
    pub delivered_to: Vec<String>,
    pub list_id: String,
    /// Marketing or bulk mail: `List-Unsubscribe`, `Precedence: bulk`, mailing-tool headers.
    pub bulk: bool,
}

/// Headers set by mass-mailing tools (marketing campaigns).
const MARKETING_HEADERS: &[&str] = &[
    "x-mailin-campaign",
    "x-sfmc-stack",
    "x-marketoid",
    "x-mktmaildkim",
    "x-sib-id",
    "x-campaign",
    "x-mailgun-tag",
    "x-mc-user",
    "x-csa-complaints",
];

/// What `history` returns: ids of added messages and the new checkpoint.
#[derive(Debug, Default)]
pub struct History {
    pub added: Vec<String>,
    pub history_id: String,
}

#[derive(Debug, thiserror::Error)]
pub enum MailError {
    /// The checkpoint is too old (Gmail keeps about a week of history).
    #[error("history checkpoint expired")]
    HistoryExpired,
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

/// What the mail module needs from a mailbox.
pub trait MailApi {
    /// Stored in `messages.source` (`gmail`, `slack`).
    fn source(&self) -> &'static str {
        super::SOURCE_GMAIL
    }
    /// Current checkpoint of the mailbox.
    fn history_id(&self) -> Result<String>;
    /// Ids of messages matching a Gmail search (`newer_than:60d`), all pages.
    fn search(&self, query: &str) -> Result<Vec<String>>;
    /// Messages added since `start`.
    fn history(&self, start: &str) -> Result<History, MailError>;
    /// Headers of a message (None: deleted since it was listed).
    fn metadata(&self, id: &str) -> Result<Option<Meta>>;
    /// Plain text body (HTML reduced to text), read at processing time, never stored.
    fn body(&self, id: &str) -> Result<String>;
    /// Create a reply draft in the thread of `original_id`; never sent. Returns the draft id.
    fn create_reply_draft(&self, _original_id: &str, _body: &str) -> Result<String> {
        bail!("this mailbox cannot hold drafts")
    }
    /// A new draft (not a reply); `to` may be empty. Never sent. Returns the draft id.
    fn create_draft(&self, _to: &str, _subject: &str, _body: &str) -> Result<String> {
        bail!("this mailbox cannot hold drafts")
    }
    /// The stored grant allows creating drafts (`gmail.compose`).
    fn can_draft(&self) -> bool {
        false
    }
    /// Drafts created since `since_ms` (milliseconds since the epoch): subject and time only.
    fn drafts_since(&self, _since_ms: i64) -> Result<Vec<DraftInfo>> {
        Ok(vec![])
    }
}

/// A draft as listed by the evening routine: no recipient, no body.
#[derive(Debug, Clone, PartialEq)]
pub struct DraftInfo {
    pub subject: String,
    pub created_ms: i64,
}

pub struct Gmail {
    pub google: Google,
}

fn url(path: &str, params: &[(&str, &str)]) -> Result<String> {
    Ok(reqwest::Url::parse_with_params(&format!("{API}{path}"), params)?.to_string())
}

impl MailApi for Gmail {
    fn history_id(&self) -> Result<String> {
        let v = self.google.req("GET", &url("/profile", &[])?, None)?;
        Ok(v["historyId"].as_str().unwrap_or_default().to_string())
    }

    fn search(&self, query: &str) -> Result<Vec<String>> {
        let mut out = vec![];
        let mut page = String::new();
        loop {
            let mut p = vec![("q", query), ("maxResults", "500")];
            if !page.is_empty() {
                p.push(("pageToken", page.as_str()));
            }
            let v = self.google.req("GET", &url("/messages", &p)?, None)?;
            out.extend(
                v["messages"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str().map(String::from)),
            );
            match v["nextPageToken"].as_str() {
                Some(t) if out.len() < 20_000 => page = t.to_string(),
                _ => return Ok(out),
            }
        }
    }

    fn history(&self, start: &str) -> Result<History, MailError> {
        let mut h = History::default();
        let mut page = String::new();
        loop {
            let mut p = vec![("startHistoryId", start), ("historyTypes", "messageAdded"), ("maxResults", "500")];
            if !page.is_empty() {
                p.push(("pageToken", page.as_str()));
            }
            let v = match self.google.req("GET", &url("/history", &p)?, None) {
                Ok(v) => v,
                Err(e) if e.to_string().contains("Google API 404") => return Err(MailError::HistoryExpired),
                Err(e) => return Err(e.into()),
            };
            parse_history(&v, &mut h);
            match v["nextPageToken"].as_str() {
                Some(t) => page = t.to_string(),
                None => return Ok(h),
            }
        }
    }

    fn metadata(&self, id: &str) -> Result<Option<Meta>> {
        // Every header: the sorting rules need routing and mailing-tool headers.
        let p = [("format", "metadata")];
        match self.google.req("GET", &url(&format!("/messages/{}", seg(id)?), &p)?, None) {
            Ok(v) => Ok(Some(parse_meta(&v))),
            Err(e) if e.to_string().contains("404 Not Found") => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn body(&self, id: &str) -> Result<String> {
        let v = self.google.req("GET", &url(&format!("/messages/{}", seg(id)?), &[("format", "full")])?, None)?;
        Ok(body_text(&v["payload"]))
    }

    fn create_reply_draft(&self, original_id: &str, body: &str) -> Result<String> {
        let p = [
            ("format", "metadata"),
            ("metadataHeaders", "From"),
            ("metadataHeaders", "Reply-To"),
            ("metadataHeaders", "Subject"),
            ("metadataHeaders", "Message-ID"),
            ("metadataHeaders", "References"),
        ];
        let original = self.google.req("GET", &url(&format!("/messages/{}", seg(original_id)?), &p)?, None)?;
        let message = serde_json::json!({ "raw": reply_mime(&original, body)?, "threadId": original["threadId"] });
        let v = self.google.req("POST", &url("/drafts", &[])?, Some(serde_json::json!({ "message": message })))?;
        v["id"].as_str().map(String::from).ok_or_else(|| anyhow::anyhow!("Gmail returned no draft id"))
    }

    fn create_draft(&self, to: &str, subject: &str, body: &str) -> Result<String> {
        let message = serde_json::json!({ "raw": new_mime(to, subject, body)? });
        let v = self.google.req("POST", &url("/drafts", &[])?, Some(serde_json::json!({ "message": message })))?;
        v["id"].as_str().map(String::from).ok_or_else(|| anyhow::anyhow!("Gmail returned no draft id"))
    }

    fn can_draft(&self) -> bool {
        self.google.has_scope(crate::accounts::GMAIL_COMPOSE)
    }

    fn drafts_since(&self, since_ms: i64) -> Result<Vec<DraftInfo>> {
        let v = self.google.req("GET", &url("/drafts", &[("maxResults", "50")])?, None)?;
        let mut out = vec![];
        for d in v["drafts"].as_array().into_iter().flatten() {
            let Some(id) = d["id"].as_str().filter(|id| draft_id_ok(id)) else { continue };
            let p = [("format", "metadata"), ("metadataHeaders", "Subject")];
            let m = self.google.req("GET", &url(&format!("/drafts/{id}"), &p)?, None)?;
            let meta = parse_meta(&m["message"]);
            if meta.internal_ms >= since_ms {
                out.push(DraftInfo { subject: meta.subject, created_ms: meta.internal_ms });
            }
        }
        out.sort_by_key(|d| d.created_ms);
        Ok(out)
    }
}

/// Draft ids look like `r-1234567890`: refuse anything else before building a URL.
fn draft_id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// A header value without line breaks (no header injection from the original mail).
fn one_line(s: &str) -> String {
    s.chars().map(|c| if c == '\r' || c == '\n' { ' ' } else { c }).collect::<String>().trim().to_string()
}

/// RFC 2047 encoded word when the value is not plain ASCII.
fn encode_header(s: &str) -> String {
    if s.is_ascii() {
        s.to_string()
    } else {
        format!("=?UTF-8?B?{}?=", base64::engine::general_purpose::STANDARD.encode(s))
    }
}

/// The raw (base64url) reply to `original` (a message read with its reply headers):
/// to its Reply-To or sender, same subject with "Re:", threaded with In-Reply-To.
pub fn reply_mime(original: &Value, body: &str) -> Result<String> {
    let m = parse_meta(original);
    let header = |name: &str| -> String {
        original["payload"]["headers"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|h| h["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name)))
            .and_then(|h| h["value"].as_str())
            .map(one_line)
            .unwrap_or_default()
    };
    let reply_to = header("Reply-To");
    let to = super::address(if reply_to.is_empty() { &m.from } else { &reply_to });
    if to.is_empty() || !to.contains('@') {
        bail!("the original mail has no sender to answer");
    }
    let subject = one_line(&m.subject);
    let subject = if subject.to_lowercase().starts_with("re:") { subject } else { format!("Re: {subject}") };
    let msg_id = header("Message-ID");
    let refs = [header("References"), msg_id.clone()].iter().filter(|x| !x.is_empty()).cloned().collect::<Vec<_>>();
    let mut mime = format!("To: {to}\r\nSubject: {}\r\n", encode_header(&subject));
    if !msg_id.is_empty() {
        mime.push_str(&format!("In-Reply-To: {msg_id}\r\nReferences: {}\r\n", refs.join(" ")));
    }
    mime.push_str(
        "MIME-Version: 1.0\r\nContent-Type: text/plain; charset=\"UTF-8\"\r\nContent-Transfer-Encoding: base64\r\n\r\n",
    );
    let encoded = base64::engine::general_purpose::STANDARD.encode(body.replace("\r\n", "\n").replace('\n', "\r\n"));
    for chunk in encoded.as_bytes().chunks(76) {
        mime.push_str(std::str::from_utf8(chunk)?);
        mime.push_str("\r\n");
    }
    Ok(base64::engine::general_purpose::URL_SAFE.encode(mime))
}

/// A new plain-text mail (draft). `to`: one address or empty; header values on one line.
pub fn new_mime(to: &str, subject: &str, body: &str) -> Result<String> {
    let to = one_line(to);
    if !to.is_empty() && (!to.contains('@') || to.contains(',') || to.contains(';') || to.contains(' ')) {
        bail!("one address only");
    }
    let mut mime = String::new();
    if !to.is_empty() {
        mime.push_str(&format!("To: {to}\r\n"));
    }
    mime.push_str(&format!("Subject: {}\r\n", encode_header(&one_line(subject))));
    mime.push_str(
        "MIME-Version: 1.0\r\nContent-Type: text/plain; charset=\"UTF-8\"\r\nContent-Transfer-Encoding: base64\r\n\r\n",
    );
    let encoded = base64::engine::general_purpose::STANDARD.encode(body.replace("\r\n", "\n").replace('\n', "\r\n"));
    for chunk in encoded.as_bytes().chunks(76) {
        mime.push_str(std::str::from_utf8(chunk)?);
        mime.push_str("\r\n");
    }
    Ok(base64::engine::general_purpose::URL_SAFE.encode(mime))
}

/// Message ids are hex; refuse anything else before building a URL with it.
fn seg(id: &str) -> Result<&str> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        bail!("bad message id");
    }
    Ok(id)
}

pub fn parse_history(v: &Value, h: &mut History) {
    for rec in v["history"].as_array().into_iter().flatten() {
        for m in rec["messagesAdded"].as_array().into_iter().flatten() {
            if let Some(id) = m["message"]["id"].as_str()
                && !h.added.iter().any(|x| x == id)
            {
                h.added.push(id.to_string());
            }
        }
    }
    if let Some(id) = v["historyId"].as_str() {
        h.history_id = id.to_string();
    }
}

pub fn parse_meta(v: &Value) -> Meta {
    let headers: Vec<(String, String)> = v["payload"]["headers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|h| Some((h["name"].as_str()?.to_ascii_lowercase(), h["value"].as_str()?.to_string())))
        .collect();
    let all = |name: &str| -> Vec<String> {
        headers.iter().filter(|(n, _)| n == &name.to_ascii_lowercase()).map(|(_, v)| v.clone()).collect()
    };
    let header = |name: &str| -> String { all(name).into_iter().next().unwrap_or_default() };
    let precedence = header("Precedence").to_ascii_lowercase();
    let bulk = !header("List-Unsubscribe").is_empty()
        || precedence == "bulk"
        || precedence == "list"
        || headers.iter().any(|(n, _)| MARKETING_HEADERS.contains(&n.as_str()));
    let mut delivered_to = all("Delivered-To");
    delivered_to.extend(all("X-Original-To"));
    Meta {
        id: v["id"].as_str().unwrap_or_default().to_string(),
        thread_id: v["threadId"].as_str().unwrap_or_default().to_string(),
        from: header("From"),
        to: header("To"),
        subject: header("Subject"),
        internal_ms: v["internalDate"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0),
        labels: v["labelIds"].as_array().into_iter().flatten().filter_map(|l| l.as_str().map(String::from)).collect(),
        snippet: v["snippet"].as_str().unwrap_or_default().to_string(),
        cc: header("Cc"),
        delivered_to,
        list_id: header("List-Id"),
        bulk,
    }
}

fn decode(data: &str) -> String {
    let engine = base64::engine::GeneralPurpose::new(
        &base64::alphabet::URL_SAFE,
        base64::engine::GeneralPurposeConfig::new()
            .with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent),
    );
    engine.decode(data.trim()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

/// First text/plain part, else the first text/html part reduced to text.
pub fn body_text(payload: &Value) -> String {
    fn find(p: &Value, mime: &str) -> Option<String> {
        if p["mimeType"].as_str() == Some(mime)
            && let Some(d) = p["body"]["data"].as_str()
        {
            return Some(decode(d));
        }
        p["parts"].as_array().into_iter().flatten().find_map(|c| find(c, mime))
    }
    find(payload, "text/plain").or_else(|| find(payload, "text/html").map(|h| html_to_text(&h))).unwrap_or_default()
}

/// Crude HTML to text: drop tags, scripts and styles, decode common entities.
pub fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 2);
    let lower = html.to_ascii_lowercase();
    let mut i = 0;
    let b = html.as_bytes();
    while i < b.len() {
        if b[i] == b'<' {
            for skip in ["<script", "<style"] {
                if lower[i..].starts_with(skip) {
                    let close = format!("</{}", &skip[1..]);
                    i = lower[i..].find(&close).map(|j| i + j).unwrap_or(b.len());
                    break;
                }
            }
            let tag_end = lower[i..].find('>').map(|j| i + j + 1).unwrap_or(b.len());
            let tag = &lower[i..tag_end];
            if tag.starts_with("<br") || tag.starts_with("<p") || tag.starts_with("</p") || tag.starts_with("<div") {
                out.push('\n');
            }
            i = tag_end;
        } else {
            let next = lower[i..].find('<').map(|j| i + j).unwrap_or(b.len());
            out.push_str(&html[i..next]);
            i = next;
        }
    }
    out.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
}

/// Remove quoted replies and signatures so only the new text reaches the model.
pub fn strip_quoted(body: &str) -> String {
    let mut out = vec![];
    for line in body.lines() {
        let t = line.trim();
        let lower = t.to_lowercase();
        let reply_header = (lower.starts_with("le ") && lower.ends_with("a écrit :"))
            || (lower.starts_with("le ") && lower.ends_with("a écrit:"))
            || (lower.starts_with("on ") && lower.ends_with("wrote:"))
            || lower.starts_with("-----original message")
            || lower.starts_with("-----message d'origine")
            || t == "--";
        if reply_header {
            break;
        }
        if !t.starts_with('>') {
            out.push(line.trim_end());
        }
    }
    let text = out.join("\n");
    // Collapse runs of blank lines.
    let mut res = String::new();
    let mut blank = 0;
    for l in text.lines() {
        if l.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        res.push_str(l);
        res.push('\n');
    }
    res.trim().to_string()
}

/// In-memory mailbox for tests.
#[derive(Default)]
pub struct FakeMail {
    pub messages: RefCell<Vec<(Meta, String)>>,
    /// The checkpoint is the number of messages; `expired` simulates a too old one.
    pub expired: RefCell<bool>,
    pub body_calls: RefCell<HashMap<String, usize>>,
    /// Listed but deleted before being read.
    pub gone: RefCell<std::collections::HashSet<String>>,
    /// Reply drafts created: (original message id, body).
    pub drafts: RefCell<Vec<(String, String)>>,
    /// Drafts already in the mailbox (written elsewhere).
    pub other_drafts: RefCell<Vec<DraftInfo>>,
    /// New drafts created: (to, subject, body).
    pub new_drafts: RefCell<Vec<(String, String, String)>>,
    /// The grant lacks `gmail.compose`.
    pub no_compose: RefCell<bool>,
}

impl FakeMail {
    pub fn push(&self, meta: Meta, body: &str) {
        self.messages.borrow_mut().push((meta, body.to_string()));
    }
}

impl MailApi for FakeMail {
    fn history_id(&self) -> Result<String> {
        Ok(self.messages.borrow().len().to_string())
    }

    fn search(&self, query: &str) -> Result<Vec<String>> {
        // Only `newer_than:Nd` / `after:EPOCH` are used; the fake returns everything.
        assert!(query.starts_with("newer_than:") || query.starts_with("after:"), "{query}");
        Ok(self.messages.borrow().iter().map(|(m, _)| m.id.clone()).collect())
    }

    fn history(&self, start: &str) -> Result<History, MailError> {
        if *self.expired.borrow() {
            return Err(MailError::HistoryExpired);
        }
        let start: usize = start.parse().map_err(|_| anyhow::anyhow!("bad start"))?;
        let msgs = self.messages.borrow();
        Ok(History {
            added: msgs.iter().skip(start).map(|(m, _)| m.id.clone()).collect(),
            history_id: msgs.len().to_string(),
        })
    }

    fn metadata(&self, id: &str) -> Result<Option<Meta>> {
        if self.gone.borrow().contains(id) {
            return Ok(None);
        }
        Ok(self.messages.borrow().iter().find(|(m, _)| m.id == id).map(|(m, _)| m.clone()))
    }

    fn body(&self, id: &str) -> Result<String> {
        *self.body_calls.borrow_mut().entry(id.to_string()).or_default() += 1;
        self.messages
            .borrow()
            .iter()
            .find(|(m, _)| m.id == id)
            .map(|(_, b)| b.clone())
            .ok_or_else(|| anyhow::anyhow!("no message {id}"))
    }

    fn create_draft(&self, to: &str, subject: &str, body: &str) -> Result<String> {
        new_mime(to, subject, body)?;
        let mut d = self.new_drafts.borrow_mut();
        d.push((to.to_string(), subject.to_string(), body.to_string()));
        Ok(format!("n-{}", d.len()))
    }

    fn can_draft(&self) -> bool {
        !*self.no_compose.borrow()
    }

    fn create_reply_draft(&self, original_id: &str, body: &str) -> Result<String> {
        if !self.messages.borrow().iter().any(|(m, _)| m.id == original_id) {
            bail!("no message {original_id}");
        }
        let mut d = self.drafts.borrow_mut();
        d.push((original_id.to_string(), body.to_string()));
        Ok(format!("r-{}", d.len()))
    }

    fn drafts_since(&self, since_ms: i64) -> Result<Vec<DraftInfo>> {
        let mut out: Vec<DraftInfo> =
            self.other_drafts.borrow().iter().filter(|d| d.created_ms >= since_ms).cloned().collect();
        for (id, _) in self.drafts.borrow().iter() {
            let subject = self.metadata(id)?.map(|m| format!("Re: {}", m.subject)).unwrap_or_default();
            out.push(DraftInfo { subject, created_ms: since_ms });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn b64(s: &str) -> String {
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(s)
    }

    #[test]
    fn parses_metadata() {
        let v = json!({
            "id": "18c", "threadId": "18a", "internalDate": "1764900000000", "snippet": "Bonjour",
            "labelIds": ["INBOX", "CATEGORY_PERSONAL"],
            "payload": {"headers": [
                {"name": "From", "value": "Alice <alice@example.org>"},
                {"name": "subject", "value": "Réunion"},
                {"name": "List-Unsubscribe", "value": "<mailto:x@example.org>"},
                {"name": "Delivered-To", "value": "me@example.com"},
                {"name": "Delivered-To", "value": "me@relay.example.edu"},
                {"name": "List-Id", "value": "<course.lists.example.edu>"}
            ]}
        });
        let m = parse_meta(&v);
        assert_eq!(m.delivered_to, vec!["me@example.com", "me@relay.example.edu"]);
        assert_eq!(m.list_id, "<course.lists.example.edu>");
        assert_eq!(m.from, "Alice <alice@example.org>");
        assert_eq!(m.subject, "Réunion");
        assert_eq!(m.internal_ms, 1_764_900_000_000);
        assert!(m.bulk);
        assert_eq!(m.labels.len(), 2);
    }

    #[test]
    fn detects_marketing_without_unsubscribe_header() {
        let v = json!({"payload": {"headers": [{"name": "X-Mailin-Campaign", "value": "12"}]}});
        assert!(parse_meta(&v).bulk);
        let v = json!({"payload": {"headers": [{"name": "List-Id", "value": "<l.example.org>"}]}});
        assert!(!parse_meta(&v).bulk, "a mailing list alone is not marketing");
    }

    #[test]
    fn prefers_plain_text_and_falls_back_to_html() {
        let p = json!({"mimeType": "multipart/alternative", "parts": [
            {"mimeType": "text/html", "body": {"data": b64("<p>HTML</p>")}},
            {"mimeType": "text/plain", "body": {"data": b64("Texte brut")}}
        ]});
        assert_eq!(body_text(&p), "Texte brut");
        let h = json!({"mimeType": "multipart/mixed", "parts": [{"mimeType": "multipart/alternative", "parts": [
            {"mimeType": "text/html", "body": {"data": b64("<style>p{}</style><p>Salut&nbsp;toi</p><br>fin")}}
        ]}]});
        assert_eq!(body_text(&h).trim(), "Salut toi\n\nfin");
    }

    #[test]
    fn strips_quoted_replies() {
        let body = "Ok pour jeudi.\n\n\n\nMerci\n\nLe lun. 1 déc. 2026, Bob a écrit :\n> ancien message\n> encore";
        assert_eq!(strip_quoted(body), "Ok pour jeudi.\n\nMerci");
        assert_eq!(strip_quoted("Hi\n> quoted\nthere\n--\nsig"), "Hi\nthere");
    }

    #[test]
    fn history_dedupes_ids() {
        let v = json!({"historyId": "99", "history": [
            {"messagesAdded": [{"message": {"id": "a"}}, {"message": {"id": "b"}}]},
            {"messagesAdded": [{"message": {"id": "a"}}]}
        ]});
        let mut h = History::default();
        parse_history(&v, &mut h);
        assert_eq!(h.added, vec!["a", "b"]);
        assert_eq!(h.history_id, "99");
    }

    #[test]
    fn reply_mime_threads_and_blocks_header_injection() {
        let original = json!({"threadId":"t1","payload":{"headers":[
            {"name":"From","value":"Ana <ana@example.org>"},
            {"name":"Subject","value":"Réunion\r\nBcc: x@evil.example"},
            {"name":"Message-ID","value":"<abc@example.org>"}]}});
        let raw = reply_mime(&original, "Bonjour,\nOui, jeudi me va.").unwrap();
        let mime = String::from_utf8(base64::engine::general_purpose::URL_SAFE.decode(raw).unwrap()).unwrap();
        assert!(mime.starts_with("To: ana@example.org\r\nSubject: =?UTF-8?B?"));
        assert!(mime.contains("In-Reply-To: <abc@example.org>\r\nReferences: <abc@example.org>\r\n"));
        assert!(!mime.contains("\r\nBcc:"), "a line break in the subject must not add a header");
        let body = mime.split("\r\n\r\n").nth(1).unwrap().replace("\r\n", "");
        let text = String::from_utf8(base64::engine::general_purpose::STANDARD.decode(body).unwrap()).unwrap();
        assert_eq!(text, "Bonjour,\r\nOui, jeudi me va.");
        let no_sender = json!({"payload":{"headers":[{"name":"Subject","value":"x"}]}});
        assert!(reply_mime(&no_sender, "x").is_err());
        assert!(draft_id_ok("r-123") && !draft_id_ok("../x") && !draft_id_ok(""));
    }

    #[test]
    fn rejects_odd_message_ids() {
        assert!(seg("18c2f").is_ok());
        assert!(seg("../x").is_err());
        assert!(seg("").is_err());
    }
}
