//! LinkedIn network: contacts, conversations and reply drafts, with a fake API and a
//! mock model (no network, no paid call). All names, addresses and texts are fictitious.

use chrono::{DateTime, TimeZone, Utc};
use second_brain::Brain;
use second_brain::config::{AccountConfig, Config};
use second_brain::inference::{Provider, Request};
use second_brain::linkedin::network;
use second_brain::linkedin::{LinkedInHttp, Reply};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::sync::{Arc, Mutex};

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 9, 19, 0, 0).unwrap()
}

#[derive(Default)]
struct Fake {
    inbox: RefCell<Vec<Value>>,
    events: RefCell<Vec<Value>>,
    calls: RefCell<Vec<String>>,
}

fn page(domain: &str, data: Vec<Value>) -> Reply {
    Reply {
        status: 200,
        body: json!({"paging": {"start": 0, "links": []},
                     "elements": [{"snapshotDomain": domain, "snapshotData": data}]}),
    }
}

impl LinkedInHttp for Fake {
    fn get(&self, path: &str) -> anyhow::Result<Reply> {
        self.calls.borrow_mut().push(path.to_string());
        if path.starts_with("/rest/memberChangeLogs") {
            return Ok(Reply { status: 200, body: json!({ "elements": self.events.borrow().clone() }) });
        }
        if path.contains("domain=CONNECTIONS") {
            return Ok(page(
                "CONNECTIONS",
                vec![
                    json!({"First Name": "Alex", "Last Name": "Martin", "URL": "https://www.linkedin.com/in/alex-m",
                           "Company": "Example Robotics", "Position": "Engineer", "Connected On": "03 Feb 2025",
                           "Email Address": "alex@robotics.example"}),
                    json!({"First Name": "Sam", "Last Name": "Doe", "URL": "https://www.linkedin.com/in/sam-d",
                           "Company": "Old Co", "Position": "Manager", "Connected On": "10 Jan 2023",
                           "Email Address": ""}),
                    json!({"First Name": "Lou", "Last Name": "Lee", "URL": "https://www.linkedin.com/in/lou-l",
                           "Company": "Fablab", "Position": "Maker", "Connected On": "12 Dec 2024"}),
                ],
            ));
        }
        if path.contains("domain=INBOX") {
            return Ok(page("INBOX", self.inbox.borrow().clone()));
        }
        Ok(Reply { status: 404, body: json!({}) })
    }
    fn post(&self, _path: &str, _body: &Value) -> anyhow::Result<Reply> {
        panic!("no write expected");
    }
}

fn msg(conv: &str, from: &str, to: &str, at: &str, text: &str) -> Value {
    let name = |u: &str| match u {
        "me" => "Me Myself",
        "alex-m" => "Alex Martin",
        "sam-d" => "Sam Doe",
        _ => "Lou Lee",
    };
    json!({"CONVERSATION ID": conv, "FROM": name(from), "TO": name(to),
           "SENDER PROFILE URL": format!("https://www.linkedin.com/in/{from}"),
           "RECIPIENT PROFILE URLS": format!("https://www.linkedin.com/in/{to}"),
           "DATE": at, "FOLDER": "INBOX", "CONTENT": text, "SUBJECT": "", "CONVERSATION TITLE": ""})
}

type Log = Arc<Mutex<Vec<(String, String)>>>;

fn provider(log: Log) -> Provider {
    Provider::Mock(Arc::new(move |req: &Request| {
        log.lock().unwrap().push((req.purpose.to_string(), req.prompt.clone()));
        let drafts: Vec<Value> = req
            .prompt
            .lines()
            .filter_map(|l| l.strip_prefix("<linkedin m=\"").or_else(|| l.strip_prefix("<followup m=\"")))
            .map(|rest| rest.split('"').next().unwrap().parse::<usize>().unwrap())
            .map(|n| json!({"m": n, "reply": format!("Salut Alex, avec plaisir ({n}).")}))
            .collect();
        Ok(json!({ "drafts": drafts }).to_string())
    }))
}

fn brain(d: &std::path::Path, log: Log) -> Brain {
    let mut c = Config { timezone: "Europe/Paris".into(), ..Default::default() };
    c.calendar.enabled = false;
    c.accounts = vec![AccountConfig {
        id: "li".into(),
        kind: "linkedin".into(),
        services: vec!["network".into()],
        ..Default::default()
    }];
    Brain::open_with(d, c, provider(log), now()).unwrap()
}

fn one<T: rusqlite::types::FromSql>(b: &Brain, sql: &str) -> T {
    b.conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn messages_waiting_get_a_draft_to_copy_and_nothing_is_kept() {
    let d = tempfile::tempdir().unwrap();
    let log: Log = Arc::default();
    let b = brain(d.path(), log.clone());
    let api = Fake::default();
    *api.inbox.borrow_mut() = vec![
        // Waiting: Alex wrote last, two days ago.
        msg("c1", "me", "alex-m", "2026-12-06 09:00:00 UTC", "Hello Alex, how is the new job?"),
        msg("c1", "alex-m", "me", "2026-12-07 18:30:00 UTC", "Great! Want to grab a coffee next week?"),
        // Answered by me: nothing to do.
        msg("c2", "sam-d", "me", "2026-12-01 10:00:00 UTC", "Thanks for the intro"),
        msg("c2", "me", "sam-d", "2026-12-02 10:00:00 UTC", "You're welcome"),
        // Too old to answer now.
        msg("c3", "lou-l", "me", "2026-10-01 10:00:00 UTC", "Are you open to opportunities?"),
    ];

    let (rep, inbox) = network::sync(&b, "li", &api).unwrap();
    assert_eq!(rep.contacts, Some(3));
    let t = rep.threads.unwrap();
    assert_eq!((t.threads, t.asked), (3, 1));
    let inbox = inbox.unwrap();
    assert_eq!(inbox.me.as_deref(), Some("https://www.linkedin.com/in/me"));
    assert_eq!(one::<String>(&b, "SELECT last_out FROM contacts WHERE url LIKE '%sam-d'"), "2026-12-02T10:00:00Z");
    assert_eq!(one::<String>(&b, "SELECT last_in FROM contacts WHERE url LIKE '%alex-m'"), "2026-12-07T18:30:00Z");
    // No message text on disk.
    let dump: String = one(&b, "SELECT group_concat(peer_name || folder || conversation) FROM linkedin_threads");
    assert!(!dump.contains("coffee"));

    // The reply: in the batched draft call, as data, with the contact's details.
    let items = network::draft_items(&b, "li", &inbox, 10).unwrap();
    assert_eq!(items.len(), 1);
    let none = |_: &str| -> Option<&dyn second_brain::mail::gmail::MailApi> { None };
    let w = second_brain::mail::drafts::write_pending(&b, &none, &items).unwrap();
    assert_eq!((w.written, w.llm_calls), (1, 1));
    let prompt = log.lock().unwrap().last().unwrap().1.clone();
    assert!(prompt.contains("<linkedin m=\"1\" from=\"Alex Martin\" company=\"Example Robotics\""), "{prompt}");
    assert!(prompt.contains("Moi: Hello Alex") && prompt.contains("Alex Martin: Great!"), "{prompt}");
    assert!(!prompt.contains("alex@robotics.example"), "e-mail addresses never reach the model");

    let ready = network::ready(&b).unwrap();
    assert_eq!(ready.len(), 1);
    assert_eq!(ready[0].body, "Salut Alex, avec plaisir (1).");
    assert_eq!(ready[0].link, "https://www.linkedin.com/messaging/thread/c1/");

    // Nothing changed: the inbox is not read again, and no new draft is asked.
    let calls = api.calls.borrow().len();
    let (rep, inbox) = network::sync(&b, "li", &api).unwrap();
    assert!(inbox.is_none() && rep.threads.is_none() && rep.contacts.is_none());
    assert_eq!(api.calls.borrow().len(), calls + 1, "only the changelog");

    // You answered in LinkedIn: the changelog says so, the draft is closed and erased.
    api.events.borrow_mut().push(json!({"id": 1, "processedAt": now().timestamp_millis(), "resourceName": "messages"}));
    api.inbox.borrow_mut().push(msg("c1", "me", "alex-m", "2026-12-09 12:00:00 UTC", "Sure, Tuesday?"));
    let (rep, _) = network::sync(&b, "li", &api).unwrap();
    assert_eq!(rep.threads.unwrap().answered, 1);
    assert!(network::ready(&b).unwrap().is_empty());
    assert_eq!(one::<i64>(&b, "SELECT count(*) FROM linkedin_drafts WHERE body IS NOT NULL"), 0);
}

#[test]
fn a_ready_draft_is_closed_by_hand() {
    let d = tempfile::tempdir().unwrap();
    let b = brain(d.path(), Arc::default());
    let api = Fake::default();
    *api.inbox.borrow_mut() = vec![
        msg("c1", "alex-m", "me", "2026-12-08 08:00:00 UTC", "Could you review my CV?"),
        msg("c2", "sam-d", "me", "2026-12-08 09:00:00 UTC", "Long time no see"),
    ];
    let (_, inbox) = network::sync(&b, "li", &api).unwrap();
    let items = network::draft_items(&b, "li", &inbox.unwrap(), 10).unwrap();
    let none = |_: &str| -> Option<&dyn second_brain::mail::gmail::MailApi> { None };
    second_brain::mail::drafts::write_pending(&b, &none, &items).unwrap();
    let ready = network::ready(&b).unwrap();
    assert_eq!(ready.len(), 2);
    assert!(network::close(&b, ready[0].kind, ready[0].id, true).unwrap());
    assert!(!network::close(&b, ready[0].kind, ready[0].id, true).unwrap(), "already closed");
    assert!(network::close(&b, ready[1].kind, ready[1].id, false).unwrap());
    assert_eq!(one::<i64>(&b, "SELECT count(*) FROM linkedin_drafts WHERE body IS NOT NULL"), 0);
    assert_eq!(
        one::<String>(&b, "SELECT group_concat(status) FROM (SELECT status FROM linkedin_drafts ORDER BY id)"),
        "done,dismissed"
    );
}

#[test]
fn follow_ups_one_per_evening_by_rules_then_written_and_listed() {
    use second_brain::linkedin::followups;
    use second_brain::linkedin::network::Kind;
    let d = tempfile::tempdir().unwrap();
    let log: Log = Arc::default();
    let b = brain(d.path(), log.clone());
    let api = Fake::default();
    *api.inbox.borrow_mut() = vec![
        // Sam: a real exchange, silent since May.
        msg("c2", "me", "sam-d", "2026-04-20 10:00:00 UTC", "Congrats on the new role!"),
        msg("c2", "sam-d", "me", "2026-04-21 10:00:00 UTC", "Thanks, the team is great"),
        msg("c2", "me", "sam-d", "2026-05-02 10:00:00 UTC", "Let's keep in touch"),
        // Alex: talked this week, nothing to follow up.
        msg("c1", "alex-m", "me", "2026-12-01 10:00:00 UTC", "See you Thursday"),
        msg("c1", "me", "alex-m", "2026-12-02 10:00:00 UTC", "Yes!"),
    ];
    network::sync(&b, "li", &api).unwrap();
    // A note of last week names Lou (whole name), never messaged on LinkedIn.
    b.conn
        .execute(
            "INSERT INTO memories(kind, content, norm_hash, occurred_on, recorded_at, origin)
             VALUES ('episodic', 'Rencontré Lou Lee au forum des entreprises, parlé impression 3D', 'h1',
                     '2026-12-05', '2026-12-05T20:00:00Z', 'llm')",
            [],
        )
        .unwrap();

    assert_eq!(followups::pick(&b, "li").unwrap().as_deref(), Some("event, Lou Lee"));
    assert_eq!(followups::pick(&b, "li").unwrap(), None, "one per evening");
    // The next evening (the first one moved back a day): the long silence.
    b.conn.execute("UPDATE linkedin_followups SET created_at='2026-12-08T19:00:00Z'", []).unwrap();
    assert_eq!(followups::pick(&b, "li").unwrap().as_deref(), Some("silence, Sam Doe"));

    let inbox = network::parse_inbox(&api.inbox.borrow());
    let items = followups::items(&b, "li", Some(&inbox), 10).unwrap();
    assert_eq!(items.len(), 2);
    assert!(items[1].transcript.contains("Moi: Let's keep in touch"), "{}", items[1].transcript);
    let none = |_: &str| -> Option<&dyn second_brain::mail::gmail::MailApi> { None };
    let w = second_brain::mail::drafts::write_pending(&b, &none, &items).unwrap();
    assert_eq!((w.written, w.llm_calls), (2, 1));
    let prompt = log.lock().unwrap().last().unwrap().1.clone();
    assert!(prompt.contains("<followup m=\"1\" to=\"Lou Lee\" company=\"Fablab\""), "{prompt}");
    assert!(prompt.contains("reason=\"event\"") && prompt.contains("reason=\"silence\" detail=\"2026-05-02\""));

    let ready = network::ready(&b).unwrap();
    assert_eq!(ready.iter().filter(|r| r.kind == Kind::Followup).count(), 2);
    let lou = ready.iter().find(|r| r.peer == "Lou Lee").unwrap();
    assert_eq!(lou.link, "https://www.linkedin.com/in/lou-l", "no conversation: the profile");
    let sam = ready.iter().find(|r| r.peer == "Sam Doe").unwrap();
    assert_eq!(sam.link, "https://www.linkedin.com/messaging/thread/c2/");
    assert_eq!(network::parse_ref(&network::ref_of(sam.kind, sam.id)), Some((Kind::Followup, sam.id)));
    assert!(network::close(&b, Kind::Followup, sam.id, false).unwrap());
    assert!(network::close(&b, Kind::Followup, lou.id, true).unwrap());

    // Cooldown: neither is proposed again, and Alex (talked this week) never is.
    b.conn.execute("UPDATE linkedin_followups SET created_at='2026-12-01T19:00:00Z'", []).unwrap();
    assert_eq!(followups::pick(&b, "li").unwrap(), None);
    assert_eq!(one::<i64>(&b, "SELECT count(*) FROM linkedin_followups WHERE body IS NOT NULL"), 0);
}

/// A message event of the changelog, as LinkedIn sends it (no name, no profile URL).
fn event(id: i64, conv: &str, author: &str, at: &str, text: &str) -> Value {
    let ms = chrono::NaiveDateTime::parse_from_str(at, "%Y-%m-%d %H:%M:%S").unwrap().and_utc().timestamp_millis();
    json!({"id": id, "resourceName": "messages", "method": "CREATE", "processedAt": ms + 500,
           "owner": "urn:li:person:ME", "actor": format!("urn:li:person:{author}"),
           "activity": {"author": format!("urn:li:person:{author}"),
                        "thread": format!("urn:li:messagingThread:{conv}"), "createdAt": ms,
                        "content": {"format": "TEXT", "content": {"string": text}}}})
}

#[test]
fn recent_messages_come_from_the_changelog() {
    let d = tempfile::tempdir().unwrap();
    let log: Log = Arc::default();
    let b = brain(d.path(), log.clone());
    let api = Fake::default();
    // The snapshot stops at the start of the month.
    *api.inbox.borrow_mut() = vec![
        msg("c1", "alex-m", "me", "2026-12-01 09:00:00 UTC", "New job, finally!"),
        msg("c1", "me", "alex-m", "2026-12-01 18:30:00 UTC", "Congrats Alex!"),
        msg("c2", "sam-d", "me", "2026-12-02 10:00:00 UTC", "Hello"),
        msg("c2", "me", "sam-d", "2026-12-02 11:00:00 UTC", "Hi Sam"),
    ];
    network::sync(&b, "li", &api).unwrap();
    assert_eq!(network::ready(&b).unwrap().len(), 0);
    assert_eq!(one::<i64>(&b, "SELECT count(*) FROM linkedin_drafts"), 0, "nothing waits yet");

    // Since then, only in the changelog: Alex writes again, a stranger opens a conversation,
    // and the snapshot's last message repeats (same second, same text).
    {
        let mut ev = api.events.borrow_mut();
        ev.push(event(1, "c1", "ALEX", "2026-12-08 20:00:00", "Coffee next week?"));
        ev.push(event(2, "c9", "NEW", "2026-12-09 08:00:00", "Bonjour, je suis Lou de Fablab"));
        ev.push(event(3, "c2", "ME", "2026-12-02 11:00:00", "Hi Sam"));
    }
    let (rep, inbox) = network::sync(&b, "li", &api).unwrap();
    assert_eq!(rep.events, 3);
    let t = rep.threads.unwrap();
    assert_eq!((t.threads, t.asked), (3, 2));
    let inbox = inbox.unwrap();
    assert_eq!(inbox.messages.iter().filter(|m| m.conversation == "c2").count(), 2, "no repeat");

    let items = network::draft_items(&b, "li", &inbox, 10).unwrap();
    let alex = items.iter().find(|i| i.peer == "Alex Martin").unwrap();
    assert!(alex.transcript.ends_with("Alex Martin: Coffee next week?"), "{}", alex.transcript);
    assert_eq!(alex.company, "Example Robotics", "the known conversation keeps its person");
    let stranger = items.iter().find(|i| i.peer == network::UNKNOWN_PEER).unwrap();
    assert!(stranger.transcript.contains("Bonjour, je suis Lou de Fablab"));
    // Nothing of the messages is stored.
    let dump: String = one(&b, "SELECT group_concat(peer_name || peer_url || conversation) FROM linkedin_threads");
    assert!(!dump.contains("Coffee") && !dump.contains("Fablab"));

    // The same events again: nothing new, the inbox is not read again.
    let (rep, inbox) = network::sync(&b, "li", &api).unwrap();
    assert_eq!(rep.events, 0);
    assert!(inbox.is_some(), "drafts wait to be written: the inbox is read for them");
}
