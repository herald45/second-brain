//! Gmail API, read only (`gmail.readonly`). Only GET requests exist here: the
//! code cannot send, delete, or label mail.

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
    fn rejects_odd_message_ids() {
        assert!(seg("18c2f").is_ok());
        assert!(seg("../x").is_err());
        assert!(seg("").is_err());
    }
}
