//! Your network from LinkedIn: contacts (connections), conversations, and the
//! replies they wait for.
//!
//! - Contacts come from the `CONNECTIONS` snapshot: name, company, position,
//!   connection date, profile URL, and the e-mail address when the person shares
//!   it (kept locally, to tie a person to their mail; never sent to the model).
//! - Conversations come from the `INBOX` snapshot. Only their metadata is stored
//!   (who, when, who wrote last). The messages are kept in memory for the pass
//!   that needs them (reply drafts), never written to disk.
//! - The changelog is the signal: the inbox is read again when it shows message
//!   activity, and at least once a week; contacts when it shows connection or
//!   invitation activity, and at least once a week.
//! - A conversation waits for a reply when the last message is from the other
//!   person, in the main folder, from the last [`REPLY_DAYS`] days. Its draft is
//!   written in the evening pass's batched draft call (`mail::drafts`) and stays
//!   here until you copy it into LinkedIn and send it yourself.

use super::{LinkedInHttp, changelog, snapshot};
use crate::actions;
use crate::brain::Brain;
use crate::db::{kv_get, kv_set};
use crate::util::{parse_ts, truncate_chars, ts};
use anyhow::Result;
use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, Utc};
use rusqlite::{OptionalExtension, params};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Shown for a person the changelog names only by id (until a newer snapshot names them).
pub const UNKNOWN_PEER: &str = "Contact LinkedIn (nom inconnu)";
/// A message older than this gets no reply draft.
pub const REPLY_DAYS: i64 = 21;
/// Snapshots read again at least this often, whatever the changelog says.
const REFRESH_DAYS: i64 = 7;
/// Messages of a conversation given to the model, the latest last.
const TRANSCRIPT_MESSAGES: usize = 6;
/// Longest message kept in a transcript (characters).
const MESSAGE_CHARS: usize = 800;

/// One message, in memory only.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub conversation: String,
    pub folder: String,
    pub from_url: String,
    pub from_name: String,
    pub to_urls: Vec<String>,
    pub to_names: String,
    pub at: DateTime<Utc>,
    pub content: String,
}

/// The inbox as read in one pass. `me`: your profile URL, guessed from the messages.
#[derive(Debug, Clone, Default)]
pub struct Inbox {
    pub me: Option<String>,
    pub messages: Vec<Message>,
    /// Entries whose date could not be read (left out).
    pub undated: usize,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Contact {
    pub url: String,
    pub name: String,
    pub company: String,
    pub position: String,
    pub email: Option<String>,
    pub connected_on: Option<NaiveDate>,
}

/// "https://www.linkedin.com/in/Alex-Ex/?x" -> "https://www.linkedin.com/in/alex-ex".
pub fn norm_url(u: &str) -> String {
    let u = u.trim();
    let u = u.split(['?', '#']).next().unwrap_or("");
    u.trim_end_matches('/').to_lowercase()
}

/// "2024-05-10 14:32:11 UTC" (the format of the INBOX snapshot), or RFC 3339.
pub fn parse_date(s: &str) -> Option<DateTime<Utc>> {
    let s = s.trim();
    NaiveDateTime::parse_from_str(s.trim_end_matches(" UTC"), "%Y-%m-%d %H:%M:%S")
        .map(|n| n.and_utc())
        .ok()
        .or_else(|| parse_ts(s).ok())
}

/// "15 Nov 2024" (the format of the CONNECTIONS snapshot).
pub fn parse_day(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.trim(), "%d %b %Y").ok()
}

fn field<'a>(e: &'a Value, k: &str) -> &'a str {
    e[k].as_str().unwrap_or("").trim()
}

/// One contact per profile URL (the last entry wins: pages overlap).
pub fn parse_connections(entries: &[Value]) -> Vec<Contact> {
    let mut by_url: BTreeMap<String, Contact> = BTreeMap::new();
    for c in parse_connection_entries(entries) {
        by_url.insert(c.url.clone(), c);
    }
    by_url.into_values().collect()
}

fn parse_connection_entries(entries: &[Value]) -> Vec<Contact> {
    entries
        .iter()
        .filter_map(|e| {
            let url = norm_url(field(e, "URL"));
            let name = format!("{} {}", field(e, "First Name"), field(e, "Last Name")).trim().to_string();
            (!url.is_empty() && !name.is_empty()).then(|| Contact {
                url,
                name,
                company: field(e, "Company").to_string(),
                position: field(e, "Position").to_string(),
                email: Some(field(e, "Email Address").to_string()).filter(|m| m.contains('@')),
                connected_on: parse_day(field(e, "Connected On")),
            })
        })
        .collect()
}

pub fn parse_inbox(entries: &[Value]) -> Inbox {
    let mut inbox = Inbox::default();
    for e in entries {
        let conversation = field(e, "CONVERSATION ID").to_string();
        if conversation.is_empty() {
            continue;
        }
        let Some(at) = parse_date(field(e, "DATE")) else {
            inbox.undated += 1;
            continue;
        };
        inbox.messages.push(Message {
            conversation,
            folder: field(e, "FOLDER").to_string(),
            from_url: norm_url(field(e, "SENDER PROFILE URL")),
            from_name: field(e, "FROM").to_string(),
            to_urls: field(e, "RECIPIENT PROFILE URLS").split(',').map(norm_url).filter(|u| !u.is_empty()).collect(),
            to_names: field(e, "TO").to_string(),
            at,
            content: field(e, "CONTENT").to_string(),
        });
    }
    inbox.messages.sort_by_key(|m| m.at);
    // The same message can come back on two overlapping pages.
    dedupe(&mut inbox.messages);
    inbox.me = guess_me(&inbox.messages);
    inbox
}

/// One message per conversation, second and text: overlapping snapshot pages, and the
/// changelog repeating what a newer snapshot already holds.
fn dedupe(msgs: &mut Vec<Message>) {
    msgs.sort_by_key(|m| m.at);
    let mut seen = HashSet::new();
    msgs.retain(|m| seen.insert((m.conversation.clone(), m.at.timestamp(), m.content.trim().to_string())));
}

/// Messages of the changelog (the last 28 days), which the snapshot lacks: LinkedIn
/// regenerates the snapshot only now and then. They carry no name nor profile URL:
/// the sender is you (the event's owner) or the other person of the conversation,
/// known from `peers` (conversation -> URL, name) when the snapshot has it, else
/// named by its member id until a newer snapshot names them.
pub fn changelog_messages(evs: &[Value], me: Option<&str>, peers: &HashMap<String, (String, String)>) -> Vec<Message> {
    let mut out = vec![];
    for e in evs {
        if e["resourceName"].as_str() != Some("messages") || e["method"].as_str() != Some("CREATE") {
            continue;
        }
        let a = &e["activity"];
        let Some(conversation) = a["thread"].as_str().and_then(|t| t.strip_prefix("urn:li:messagingThread:")) else {
            continue;
        };
        let content = a["content"]["content"]["string"].as_str().or(a["content"]["fallback"].as_str()).unwrap_or("");
        let at = a["createdAt"]
            .as_i64()
            .or(a["deliveredAt"].as_i64())
            .or(e["capturedAt"].as_i64())
            .and_then(DateTime::from_timestamp_millis);
        let (Some(at), false) = (at, content.trim().is_empty()) else { continue };
        let owner = e["owner"].as_str().or(a["owner"].as_str()).unwrap_or("");
        let author = a["author"].as_str().unwrap_or("");
        let from_me = !owner.is_empty() && author == owner;
        let (peer_url, peer_name) = peers.get(conversation).cloned().unwrap_or_default();
        let me_url = me.unwrap_or(owner).to_string();
        let (from_url, from_name, to_urls) = if from_me {
            (me_url, String::new(), vec![peer_url.clone()].into_iter().filter(|u| !u.is_empty()).collect())
        } else {
            let url = if peer_url.is_empty() { author.to_string() } else { peer_url.clone() };
            (url, peer_name.clone(), vec![me_url])
        };
        out.push(Message {
            conversation: conversation.to_string(),
            folder: "INBOX".into(),
            from_url,
            from_name,
            to_urls,
            to_names: if from_me { peer_name } else { String::new() },
            at,
            content: content.trim().to_string(),
        });
    }
    out
}

/// The snapshot inbox completed with the changelog's messages.
fn merge_changelog(brain: &Brain, account: &str, inbox: &mut Inbox, evs: &[Value]) -> Result<()> {
    let mut peers: HashMap<String, (String, String)> = HashMap::new();
    let mut st = brain.conn.prepare(
        "SELECT conversation, peer_url, peer_name FROM linkedin_threads WHERE account=?1 AND peer_url != ''",
    )?;
    for r in
        st.query_map([account], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?
    {
        let (c, u, n) = r?;
        peers.insert(c, (u, n));
    }
    let me = inbox.me.clone();
    for m in &inbox.messages {
        let other = if Some(&m.from_url) != me.as_ref() {
            Some((m.from_url.clone(), m.from_name.clone()))
        } else {
            m.to_urls.first().map(|u| (u.clone(), m.to_names.clone()))
        };
        if let Some(o) = other.filter(|(u, _)| !u.is_empty()) {
            peers.insert(m.conversation.clone(), o);
        }
    }
    inbox.messages.extend(changelog_messages(evs, me.as_deref(), &peers));
    dedupe(&mut inbox.messages);
    Ok(())
}

/// The inbox as complete as LinkedIn allows: snapshot, then the changelog's last 28 days.
pub fn read_inbox(brain: &Brain, account: &str, api: &dyn LinkedInHttp) -> Result<Inbox> {
    let mut ib = parse_inbox(&snapshot(api, "INBOX")?);
    let evs = changelog(api, brain.now().timestamp_millis() - 28 * 86_400_000).unwrap_or_default();
    merge_changelog(brain, account, &mut ib, &evs)?;
    Ok(ib)
}

/// You are in every conversation: the profile URL found in the most conversations.
fn guess_me(msgs: &[Message]) -> Option<String> {
    let mut seen: HashMap<&str, HashSet<&str>> = HashMap::new();
    for m in msgs {
        for u in std::iter::once(&m.from_url).chain(m.to_urls.iter()).filter(|u| !u.is_empty()) {
            seen.entry(u.as_str()).or_default().insert(m.conversation.as_str());
        }
    }
    let mut v: Vec<(&str, usize)> = seen.into_iter().map(|(u, c)| (u, c.len())).collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    match v.as_slice() {
        [(u, n), rest @ ..] if *n >= 2 && rest.first().is_none_or(|(_, m)| m < n) => Some(u.to_string()),
        [(u, _)] => Some(u.to_string()),
        _ => None,
    }
}

/// Insert or update contacts (none is removed: a person you unfollowed keeps their history).
pub fn store_contacts(brain: &Brain, account: &str, contacts: &[Contact]) -> Result<usize> {
    let now = ts(brain.now());
    let tx = brain.conn.unchecked_transaction()?;
    for c in contacts {
        tx.execute(
            "INSERT INTO contacts(account, url, name, company, position, email, connected_on, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(account, url) DO UPDATE SET name=excluded.name, company=excluded.company,
               position=excluded.position, email=COALESCE(excluded.email, contacts.email),
               connected_on=COALESCE(excluded.connected_on, contacts.connected_on), updated_at=excluded.updated_at",
            params![account, c.url, c.name, c.company, c.position, c.email, c.connected_on.map(|d| d.to_string()), now],
        )?;
    }
    tx.commit()?;
    Ok(contacts.len())
}

#[derive(Debug, Default, PartialEq)]
pub struct ThreadReport {
    pub threads: usize,
    /// New reply drafts asked.
    pub asked: usize,
    /// Drafts closed because you answered in LinkedIn meanwhile.
    pub answered: usize,
}

/// Store the conversations' metadata, update the contacts' last exchanges, and ask
/// a reply draft for each conversation waiting for one.
pub fn store_threads(brain: &Brain, account: &str, inbox: &Inbox) -> Result<ThreadReport> {
    let mut rep = ThreadReport::default();
    let Some(me) = inbox.me.as_deref() else { return Ok(rep) };
    let mut convs: BTreeMap<&str, Vec<&Message>> = BTreeMap::new();
    for m in &inbox.messages {
        convs.entry(m.conversation.as_str()).or_default().push(m);
    }
    let now = brain.now();
    let tx = brain.conn.unchecked_transaction()?;
    for (conv, msgs) in convs {
        let Some(last) = msgs.last() else { continue };
        // The other person: the first sender or recipient who is not you.
        let peer = msgs.iter().find_map(|m| {
            if !m.from_url.is_empty() && m.from_url != me {
                Some((m.from_url.clone(), m.from_name.clone()))
            } else {
                m.to_urls.iter().find(|u| *u != me).map(|u| (u.clone(), m.to_names.clone()))
            }
        });
        let (peer_url, peer_name) = peer.unwrap_or_default();
        let from_me = last.from_url == me;
        tx.execute(
            "INSERT INTO linkedin_threads(account, conversation, peer_url, peer_name, folder, messages, last_at,
                                          last_from_me, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(account, conversation) DO UPDATE SET peer_url=excluded.peer_url,
               peer_name=excluded.peer_name, folder=excluded.folder, messages=excluded.messages,
               last_at=excluded.last_at, last_from_me=excluded.last_from_me, updated_at=excluded.updated_at",
            params![
                account,
                conv,
                peer_url,
                truncate_chars(&peer_name, 120),
                last.folder,
                msgs.len() as i64,
                ts(last.at),
                from_me,
                ts(now)
            ],
        )?;
        rep.threads += 1;
        let thread_id: i64 = tx.query_row(
            "SELECT id FROM linkedin_threads WHERE account=?1 AND conversation=?2",
            params![account, conv],
            |r| r.get(0),
        )?;
        if !peer_url.is_empty() {
            let last_in = msgs.iter().rev().find(|m| m.from_url == peer_url).map(|m| ts(m.at));
            let last_out = msgs.iter().rev().find(|m| m.from_url == me).map(|m| ts(m.at));
            tx.execute(
                "UPDATE contacts SET last_in = CASE WHEN ?3 IS NOT NULL AND (last_in IS NULL OR ?3 > last_in)
                                                    THEN ?3 ELSE last_in END,
                                     last_out = CASE WHEN ?4 IS NOT NULL AND (last_out IS NULL OR ?4 > last_out)
                                                     THEN ?4 ELSE last_out END
                 WHERE account=?1 AND url=?2",
                params![account, peer_url, last_in, last_out],
            )?;
        }
        let for_at = ts(last.at);
        if from_me {
            // Answered in LinkedIn: the drafts of this conversation are no longer needed.
            rep.answered += tx.execute(
                "UPDATE linkedin_drafts SET status='done', body=NULL
                 WHERE thread_id=?1 AND status IN ('pending','ready')",
                [thread_id],
            )?;
            continue;
        }
        // A newer message replaces the draft written for an older one.
        tx.execute(
            "UPDATE linkedin_drafts SET status='dismissed', body=NULL, error='newer message'
             WHERE thread_id=?1 AND for_at < ?2 AND status IN ('pending','ready')",
            params![thread_id, for_at],
        )?;
        let waiting = !peer_url.is_empty()
            && last.from_url == peer_url
            && !last.folder.eq_ignore_ascii_case("ARCHIVE")
            && now - last.at <= Duration::days(REPLY_DAYS);
        if waiting {
            rep.asked += tx.execute(
                "INSERT OR IGNORE INTO linkedin_drafts(thread_id, for_at, created_at) VALUES (?1, ?2, ?3)",
                params![thread_id, for_at, ts(now)],
            )?;
        }
    }
    tx.commit()?;
    Ok(rep)
}

fn key(account: &str, what: &str) -> String {
    format!("linkedin:{account}:{what}")
}

/// Was `what` read in the last [`REFRESH_DAYS`] days?
fn fresh(brain: &Brain, account: &str, what: &str) -> Result<bool> {
    Ok(kv_get(&brain.conn, &key(account, what))?
        .and_then(|s| parse_ts(&s).ok())
        .is_some_and(|t| brain.now() - t < Duration::days(REFRESH_DAYS)))
}

#[derive(Debug, Default)]
pub struct SyncReport {
    pub events: usize,
    pub contacts: Option<usize>,
    pub threads: Option<ThreadReport>,
    /// Messages whose date could not be read.
    pub undated: usize,
    /// Short reasons, never data.
    pub warnings: Vec<String>,
}

/// Read what changed (no model call). Returns the inbox when it was read, for the
/// draft writing of the same pass.
pub fn sync(brain: &Brain, account: &str, api: &dyn LinkedInHttp) -> Result<(SyncReport, Option<Inbox>)> {
    let mut rep = SyncReport::default();
    let now = brain.now();
    let since = kv_get(&brain.conn, &key(account, "changelog_ms"))?.and_then(|s| s.parse::<i64>().ok());
    let (mut messages_moved, mut network_moved) = (false, false);
    // The whole window is read each time (a few events): the new ones are the signal,
    // all of them complete the inbox, which the snapshot gives only up to its last build.
    let evs = match changelog(api, now.timestamp_millis() - 28 * 86_400_000) {
        Ok(evs) => {
            let fresh_evs: Vec<&Value> =
                evs.iter().filter(|e| since.is_none_or(|s| e["processedAt"].as_i64().unwrap_or(0) > s)).collect();
            rep.events = fresh_evs.len();
            for e in &fresh_evs {
                let r = e["resourceName"].as_str().unwrap_or("").to_lowercase();
                messages_moved |= r.contains("message") || r.contains("conversation");
                network_moved |= r.contains("connection") || r.contains("invitation");
            }
            if let Some(last) = evs.iter().filter_map(|e| e["processedAt"].as_i64()).max() {
                kv_set(&brain.conn, &key(account, "changelog_ms"), &last.to_string())?;
            }
            evs
        }
        Err(e) => {
            // Without the signal, read everything: nothing is missed.
            rep.warnings.push(format!("changelog not read ({})", truncate_chars(&format!("{e:#}"), 160)));
            (messages_moved, network_moved) = (true, true);
            vec![]
        }
    };
    if network_moved || !fresh(brain, account, "contacts_at")? {
        let contacts = parse_connections(&snapshot(api, "CONNECTIONS")?);
        rep.contacts = Some(store_contacts(brain, account, &contacts)?);
        kv_set(&brain.conn, &key(account, "contacts_at"), &ts(now))?;
    }
    let mut inbox = None;
    if messages_moved || !fresh(brain, account, "inbox_at")? || pending_without_text(brain, account)? > 0 {
        let mut ib = parse_inbox(&snapshot(api, "INBOX")?);
        rep.undated = ib.undated;
        merge_changelog(brain, account, &mut ib, &evs)?;
        if ib.me.is_none() && !ib.messages.is_empty() {
            rep.warnings.push("your profile could not be told apart in the inbox: no reply asked".into());
        }
        rep.threads = Some(store_threads(brain, account, &ib)?);
        kv_set(&brain.conn, &key(account, "inbox_at"), &ts(now))?;
        inbox = Some(ib);
    }
    Ok((rep, inbox))
}

/// Drafts still to be written for this account.
fn pending_without_text(brain: &Brain, account: &str) -> Result<i64> {
    Ok(brain.conn.query_row(
        "SELECT COUNT(*) FROM linkedin_drafts d JOIN linkedin_threads t ON t.id = d.thread_id
         WHERE t.account=?1 AND d.status='pending' AND d.body IS NULL",
        [account],
        |r| r.get(0),
    )?)
}

/// Why a follow-up is proposed, and its detail ("2026-03-14", "3 ans"…).
#[derive(Debug, Clone, PartialEq)]
pub struct Followup {
    pub reason: String,
    pub detail: String,
}

/// A conversation to answer, or a follow-up to write, as given to the batched draft call.
#[derive(Debug, Clone, PartialEq)]
pub struct DraftItem {
    /// `linkedin_drafts.id`, or `linkedin_followups.id` when `followup` is set.
    pub draft_id: i64,
    pub peer: String,
    pub company: String,
    pub position: String,
    /// The last messages, "Name: text", the latest last (may be empty for a follow-up).
    pub transcript: String,
    /// What your notes say about the person or their company (may be empty).
    pub notes: String,
    pub followup: Option<Followup>,
}

/// The last `n` messages of a conversation, "[date] Name: text" ("Moi" for you).
pub fn transcript(brain: &Brain, inbox: &Inbox, conversation: &str, n: usize) -> Option<String> {
    let me = inbox.me.as_deref().unwrap_or("");
    let msgs: Vec<&Message> = inbox.messages.iter().filter(|m| m.conversation == conversation).collect();
    if msgs.is_empty() {
        return None;
    }
    Some(
        msgs[msgs.len().saturating_sub(n)..]
            .iter()
            .map(|m| {
                let who = if m.from_url == me { "Moi".to_string() } else { m.from_name.clone() };
                let date = brain.local(m.at).format("%Y-%m-%d");
                format!("[{date}] {who}: {}", truncate_chars(m.content.trim(), MESSAGE_CHARS))
            })
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

/// The waiting drafts of `account`, with their conversation read from `inbox`, at most `max`.
pub fn draft_items(brain: &Brain, account: &str, inbox: &Inbox, max: usize) -> Result<Vec<DraftItem>> {
    let rows: Vec<(i64, String, String, String)> = brain
        .conn
        .prepare(
            "SELECT d.id, t.conversation, t.peer_url, COALESCE(NULLIF(t.peer_name, ''), ?2) FROM linkedin_drafts d
             JOIN linkedin_threads t ON t.id = d.thread_id
             WHERE t.account=?1 AND d.status='pending' AND d.body IS NULL ORDER BY d.id",
        )?
        .query_map(params![account, UNKNOWN_PEER], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut out = vec![];
    for (id, conv, peer_url, peer_name) in rows {
        if out.len() >= max {
            break;
        }
        let Some(transcript) = transcript(brain, inbox, &conv, TRANSCRIPT_MESSAGES) else {
            brain.conn.execute(
                "UPDATE linkedin_drafts SET status='failed', error='conversation unavailable' WHERE id=?1",
                [id],
            )?;
            continue;
        };
        let (company, position): (String, String) = brain
            .conn
            .query_row(
                "SELECT company, position FROM contacts WHERE account=?1 AND url=?2",
                params![account, peer_url],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .unwrap_or_default();
        let (notes, _) = crate::retrieval::memory_context(brain, &format!("{peer_name} {company}"), 300)?;
        out.push(DraftItem { draft_id: id, peer: peer_name, company, position, transcript, notes, followup: None });
    }
    Ok(out)
}

/// Keep the text written for an item (None: the model wrote none).
pub fn store_reply(brain: &Brain, item: &DraftItem, reply: Option<&str>) -> Result<usize> {
    let table = if item.followup.is_some() { "linkedin_followups" } else { "linkedin_drafts" };
    Ok(match reply {
        Some(body) => brain.conn.execute(
            &format!(
                "UPDATE {table} SET body=?2, status='ready', written_at=?3, error=NULL WHERE id=?1 AND status='pending'"
            ),
            params![item.draft_id, body, ts(brain.now())],
        )?,
        None => brain.conn.execute(
            &format!("UPDATE {table} SET status='failed', error='nothing written' WHERE id=?1 AND body IS NULL"),
            [item.draft_id],
        )?,
    })
}

/// Kind of a ready text: an answer to a message, or a follow-up you start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Reply,
    Followup,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Reply => "reply",
            Kind::Followup => "followup",
        }
    }
    pub fn parse(s: &str) -> Option<Kind> {
        match s {
            "reply" | "replies" | "drafts" => Some(Kind::Reply),
            "followup" | "followups" => Some(Kind::Followup),
            _ => None,
        }
    }
    fn table(self) -> &'static str {
        match self {
            Kind::Reply => "linkedin_drafts",
            Kind::Followup => "linkedin_followups",
        }
    }
}

/// "r12" (reply #12) or "f3" (follow-up #3): how texts are named in listings and commands.
pub fn ref_of(kind: Kind, id: i64) -> String {
    format!("{}{id}", if kind == Kind::Followup { 'f' } else { 'r' })
}

/// Read "r12", "f3" or "12" (a reply).
pub fn parse_ref(s: &str) -> Option<(Kind, i64)> {
    let s = s.trim().trim_start_matches('#');
    let (kind, n) = match s.chars().next()? {
        'f' | 'F' => (Kind::Followup, &s[1..]),
        'r' | 'R' => (Kind::Reply, &s[1..]),
        _ => (Kind::Reply, s),
    };
    n.parse().ok().map(|n| (kind, n))
}

/// A text ready to copy into LinkedIn.
#[derive(Debug, Clone, PartialEq)]
pub struct Ready {
    pub kind: Kind,
    pub id: i64,
    pub account: String,
    pub peer: String,
    pub company: String,
    pub body: String,
    pub written_at: String,
    /// Follow-ups: why ("event", "silence", "anniversary") and its detail.
    pub reason: Option<Followup>,
    /// Opens the conversation in LinkedIn (or the profile, without one).
    pub link: String,
}

/// Replies first, then follow-ups, oldest first.
pub fn ready(brain: &Brain) -> Result<Vec<Ready>> {
    let mut st = brain.conn.prepare(
        "SELECT d.id, t.account, COALESCE(NULLIF(t.peer_name, ''), ?1), COALESCE(c.company, ''), d.body,
                d.written_at, t.conversation
         FROM linkedin_drafts d JOIN linkedin_threads t ON t.id = d.thread_id
         LEFT JOIN contacts c ON c.account = t.account AND c.url = t.peer_url
         WHERE d.status='ready' AND d.body IS NOT NULL ORDER BY d.written_at, d.id",
    )?;
    let mut rows: Vec<Ready> = st
        .query_map([UNKNOWN_PEER], |r| {
            let conv: String = r.get(6)?;
            Ok(Ready {
                kind: Kind::Reply,
                id: r.get(0)?,
                account: r.get(1)?,
                peer: r.get(2)?,
                company: r.get(3)?,
                body: r.get(4)?,
                written_at: r.get(5)?,
                reason: None,
                link: format!("https://www.linkedin.com/messaging/thread/{conv}/"),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut st = brain.conn.prepare(
        "SELECT f.id, c.account, c.name, c.company, f.body, f.written_at, f.reason, f.detail, c.url,
                (SELECT t.conversation FROM linkedin_threads t WHERE t.account=c.account AND t.peer_url=c.url
                 ORDER BY t.last_at DESC LIMIT 1)
         FROM linkedin_followups f JOIN contacts c ON c.id = f.contact_id
         WHERE f.status='ready' AND f.body IS NOT NULL ORDER BY f.written_at, f.id",
    )?;
    let follow = st.query_map([], |r| {
        let url: String = r.get(8)?;
        let conv: Option<String> = r.get(9)?;
        Ok(Ready {
            kind: Kind::Followup,
            id: r.get(0)?,
            account: r.get(1)?,
            peer: r.get(2)?,
            company: r.get(3)?,
            body: r.get(4)?,
            written_at: r.get(5)?,
            reason: Some(Followup { reason: r.get(6)?, detail: r.get(7)? }),
            link: match conv {
                Some(c) => format!("https://www.linkedin.com/messaging/thread/{c}/"),
                None => url,
            },
        })
    })?;
    for f in follow {
        rows.push(f?);
    }
    Ok(rows)
}

/// You sent it (`sent`) or dropped it: the text is erased. False: no such ready text.
pub fn close(brain: &Brain, kind: Kind, id: i64, sent: bool) -> Result<bool> {
    let status = if sent { "done" } else { "dismissed" };
    let tx = brain.conn.unchecked_transaction()?;
    let closed_at = if kind == Kind::Followup { ", closed_at=?3" } else { "" };
    let sql = format!("UPDATE {} SET status=?2, body=NULL{closed_at} WHERE id=?1 AND status='ready'", kind.table());
    let n = if kind == Kind::Followup {
        tx.execute(&sql, params![id, status, ts(brain.now())])?
    } else {
        tx.execute(&sql, params![id, status])?
    };
    if n > 0 {
        let what = if sent { "marked as sent" } else { "dropped" };
        let label = if kind == Kind::Followup { "follow-up" } else { "reply draft" };
        actions::log(&tx, "user", "linkedin_draft", &format!("LinkedIn {label} #{id} {what}"), None)?;
    }
    tx.commit()?;
    Ok(n > 0)
}

/// The evening pass for every connected LinkedIn account: sync, choose tonight's
/// follow-up, then the items to write (with the inbox read again when something
/// waits from an earlier pass). Never fails: problems come back as short messages.
pub fn evening(brain: &Brain, max_items: usize) -> (Vec<String>, Vec<DraftItem>) {
    let mut msgs = vec![];
    let mut items = vec![];
    for a in brain.cfg.accounts.iter().filter(|a| a.kind == crate::config::KIND_LINKEDIN) {
        let id = a.id.as_str();
        if super::token(brain, id).ok().flatten().is_none() {
            continue;
        }
        let res = super::connect(brain, id).and_then(|api| {
            let (rep, mut inbox) = sync(brain, id, &api)?;
            let picked = super::followups::pick(brain, id)?;
            if inbox.is_none() && super::followups::waiting(brain, id)? > 0 {
                inbox = Some(read_inbox(brain, id, &api)?);
            }
            let mut found = vec![];
            if let Some(ib) = &inbox {
                found = draft_items(brain, id, ib, max_items.saturating_sub(items.len()))?;
            }
            let room = max_items.saturating_sub(items.len() + found.len());
            found.extend(super::followups::items(brain, id, inbox.as_ref(), room)?);
            Ok((rep, picked, found))
        });
        match res {
            Ok((rep, picked, found)) => {
                if let Some(t) = &rep.threads
                    && t.asked > 0
                {
                    msgs.push(format!("Evening pass: LinkedIn {id}: {} message(s) waiting for a reply", t.asked));
                }
                if let Some(p) = picked {
                    msgs.push(format!("Evening pass: LinkedIn {id}: follow-up proposed ({p})"));
                }
                msgs.extend(rep.warnings.into_iter().map(|w| format!("Evening pass: LinkedIn {id}: {w}")));
                items.extend(found);
            }
            Err(e) => {
                msgs.push(format!("Evening pass: LinkedIn {id} not read ({})", truncate_chars(&format!("{e:#}"), 160)))
            }
        }
    }
    (msgs, items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn dates_and_urls() {
        assert_eq!(parse_date("2024-05-10 14:32:11 UTC").unwrap().to_rfc3339(), "2024-05-10T14:32:11+00:00");
        assert!(parse_date("hier").is_none());
        assert_eq!(parse_day("15 Nov 2024"), NaiveDate::from_ymd_opt(2024, 11, 15));
        assert_eq!(norm_url(" https://www.linkedin.com/in/Alex-Ex/?trk=1 "), "https://www.linkedin.com/in/alex-ex");
    }

    #[test]
    fn connections_need_a_url_and_a_name() {
        let c = parse_connections(&[
            json!({"First Name": "Alex", "Last Name": "Example", "URL": "https://www.linkedin.com/in/alex",
                   "Company": "Example Co", "Position": "Engineer", "Connected On": "03 Feb 2025",
                   "Email Address": ""}),
            json!({"First Name": "", "Last Name": "", "URL": "https://www.linkedin.com/in/ghost"}),
            json!({"First Name": "Sam", "Last Name": "Doe", "URL": ""}),
            json!({"First Name": "Alex", "Last Name": "Example", "URL": "https://www.linkedin.com/in/Alex/",
                   "Company": "Example Co", "Position": "Engineer", "Connected On": "03 Feb 2025"}),
        ]);
        assert_eq!(c.len(), 1, "one contact per profile URL");
        assert_eq!(c[0].email, None);
        assert_eq!(c[0].connected_on, NaiveDate::from_ymd_opt(2025, 2, 3));
    }

    fn msg(conv: &str, from: &str, to: &str, at: &str) -> Value {
        json!({"CONVERSATION ID": conv, "FROM": from.to_uppercase(), "TO": to.to_uppercase(),
               "SENDER PROFILE URL": format!("https://www.linkedin.com/in/{from}"),
               "RECIPIENT PROFILE URLS": format!("https://www.linkedin.com/in/{to}"),
               "DATE": at, "FOLDER": "INBOX", "CONTENT": format!("hello from {from}")})
    }

    #[test]
    fn me_is_in_every_conversation() {
        let ib = parse_inbox(&[
            msg("c1", "alex", "me", "2026-12-01 10:00:00 UTC"),
            msg("c2", "me", "sam", "2026-12-02 10:00:00 UTC"),
            msg("c2", "sam", "me", "2026-12-03 10:00:00 UTC"),
            msg("c2", "sam", "me", "2026-12-03 10:00:00 UTC"),
            json!({"CONVERSATION ID": "c3", "DATE": "bad"}),
        ]);
        assert_eq!(ib.me.as_deref(), Some("https://www.linkedin.com/in/me"));
        assert_eq!(ib.undated, 1);
        assert_eq!(ib.messages.len(), 3);
        // One conversation alone: nobody can be told apart.
        let one = parse_inbox(&[msg("c1", "alex", "me", "2026-12-01 10:00:00 UTC")]);
        assert_eq!(one.me, None);
    }
}
