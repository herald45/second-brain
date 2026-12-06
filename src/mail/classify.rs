//! Deterministic mail sorting: no model call. Order (first match wins):
//! 1. drafts, spam, trash, `mail.ignore` / `mail.ignore_subjects`: not stored at all;
//! 2. sensitive senders: sender and date only;
//! 3. watched senders (`[[mail.watch]]`): alert, or low importance for `except`;
//! 4. rules learned from the user's answers (`mail_rules` table);
//! 5. configured rules (`[[mail.rules]]`), checked before the bulk test so that
//!    mailing lists of a known sender keep their category;
//! 6. bulk / marketing / skipped Gmail categories: newsletter, low importance;
//! 7. the rest waits for the model.

use super::gmail::Meta;
use crate::config::{MAIL_NEWSLETTER, MailConfig, MailRule};
use crate::gcal_admin::fold;
use anyhow::Result;
use rusqlite::Connection;

/// Lowercased address inside `Name <a@b.c>` (or the whole value).
pub fn address(header: &str) -> String {
    let h = header.trim();
    let inner = match (h.rfind('<'), h.rfind('>')) {
        (Some(a), Some(b)) if b > a => &h[a + 1..b],
        _ => h,
    };
    inner.trim().trim_matches('"').to_lowercase()
}

/// Every address of a To/Cc style header.
pub fn addresses(header: &str) -> Vec<String> {
    header.split(',').map(address).filter(|a| !a.is_empty()).collect()
}

/// Rule "example.org" (or "@example.org") matches the domain and its subdomains;
/// "a@b.c" matches one address.
pub fn rule_matches(rule: &str, addr: &str) -> bool {
    let rule = rule.trim().to_lowercase();
    if rule.is_empty() || addr.is_empty() {
        return false;
    }
    if rule.contains('@') && !rule.starts_with('@') {
        return addr == rule;
    }
    let rule = rule.trim_start_matches('@');
    let domain = addr.rsplit('@').next().unwrap_or("");
    domain == rule || domain.ends_with(&format!(".{rule}"))
}

/// Subject without reply/forward prefixes, folded (lowercase, no accents).
pub fn bare_subject(subject: &str) -> String {
    let mut s = fold(subject.trim());
    loop {
        let before = s.len();
        for p in ["re:", "re :", "fwd:", "fw:", "tr:", "tr :", "fwd :"] {
            if let Some(rest) = s.strip_prefix(p) {
                s = rest.trim_start().to_string();
            }
        }
        if s.len() == before {
            return s;
        }
    }
}

/// A rule learned from an answer of the user.
#[derive(Debug, Clone, PartialEq)]
pub struct Learned {
    /// "sender" (exact address) or "subject" (folded fragment).
    pub kind: String,
    pub value: String,
    /// "low" or "normal" (keep).
    pub importance: Option<String>,
    pub category: Option<String>,
}

pub fn load_learned(conn: &Connection) -> Result<Vec<Learned>> {
    let mut st = conn.prepare("SELECT kind, value, importance, category FROM mail_rules ORDER BY id")?;
    let rows = st
        .query_map([], |r| {
            Ok(Learned { kind: r.get(0)?, value: r.get(1)?, importance: r.get(2)?, category: r.get(3)? })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

impl Learned {
    pub fn matches(&self, from: &str, subject: &str) -> bool {
        match self.kind.as_str() {
            "sender" => self.value == from,
            "subject" => !self.value.is_empty() && fold(subject).contains(&self.value),
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    pub store: bool,
    /// pending (waits for the model) | skipped | sensitive | done
    pub status: &'static str,
    pub category: Option<String>,
    /// normal | low
    pub importance: &'static str,
    pub watch: Option<String>,
    pub alert: bool,
    /// Gmail's snippet is a piece of the body: kept only for ordinary mail.
    pub keep_snippet: bool,
}

impl Decision {
    fn drop() -> Decision {
        Decision {
            store: false,
            status: "skipped",
            category: None,
            importance: "low",
            watch: None,
            alert: false,
            keep_snippet: false,
        }
    }

    fn new(status: &'static str, category: Option<String>, importance: &'static str) -> Decision {
        Decision { store: true, status, category, importance, watch: None, alert: false, keep_snippet: true }
    }
}

fn rule_hit(r: &MailRule, from: &str, recipients: &[String], m: &Meta, subject: &str) -> bool {
    let any = |rules: &[String], addrs: &[String]| addrs.iter().any(|a| rules.iter().any(|r| rule_matches(r, a)));
    let delivered: Vec<String> = m.delivered_to.iter().map(|d| address(d)).collect();
    let list = fold(&m.list_id);
    any(&r.from, &[from.to_string()])
        || any(&r.to, recipients)
        || any(&r.delivered_to, &delivered)
        || r.subject_prefix.iter().any(|p| !p.trim().is_empty() && subject.starts_with(&fold(p.trim())))
        || r.list_id.iter().any(|l| !l.trim().is_empty() && list.contains(&fold(l.trim())))
}

/// Sort one message (see the module documentation for the order).
pub fn classify(cfg: &MailConfig, sensitive: &[String], learned: &[Learned], m: &Meta) -> Decision {
    if m.labels.iter().any(|l| l == "DRAFT" || l == "SPAM" || l == "TRASH") {
        return Decision::drop();
    }
    let from = address(&m.from);
    let outgoing = m.labels.iter().any(|l| l == "SENT");
    let mut recipients = addresses(&m.to);
    recipients.extend(addresses(&m.cc));
    // Mail written by the user is judged on its recipients too.
    let mut parties = vec![from.clone()];
    if outgoing {
        parties.extend(recipients.iter().cloned());
    }
    let hit = |rules: &[String]| parties.iter().any(|a| rules.iter().any(|r| rule_matches(r, a)));
    let subject = bare_subject(&m.subject);
    let folded_subject = fold(&m.subject);

    if hit(&cfg.ignore)
        || cfg.ignore_subjects.iter().any(|s| !s.trim().is_empty() && folded_subject.contains(&fold(s.trim())))
    {
        return Decision::drop();
    }
    if hit(sensitive) {
        let mut d = Decision::new("sensitive", None, "normal");
        d.keep_snippet = false;
        return d;
    }
    for w in &cfg.watch {
        if !hit(&w.from) {
            continue;
        }
        let sender = fold(&m.from);
        if w.except.iter().any(|e| {
            let e = fold(e.trim());
            !e.is_empty() && (sender.contains(&e) || folded_subject.contains(&e))
        }) {
            let mut d = Decision::new("skipped", Some(MAIL_NEWSLETTER.into()), "low");
            d.keep_snippet = false;
            return d;
        }
        let status = if w.summary_mode == "model" && !outgoing { "pending" } else { "done" };
        return Decision {
            store: true,
            status,
            category: Some(w.name.clone()),
            importance: "normal",
            watch: Some(w.name.clone()),
            alert: !outgoing,
            keep_snippet: false,
        };
    }
    let mut keep = false;
    if let Some(l) = learned.iter().rev().find(|l| l.matches(&from, &m.subject)) {
        if l.importance.as_deref() == Some("low") {
            let cat = l.category.clone().unwrap_or_else(|| MAIL_NEWSLETTER.into());
            return Decision::new("skipped", Some(cat), "low");
        }
        if let Some(c) = &l.category {
            return Decision::new("pending", Some(c.clone()), "normal");
        }
        keep = l.importance.as_deref() == Some("normal");
    }
    if let Some(r) = cfg.rules.iter().find(|r| rule_hit(r, &from, &recipients, m, &subject)) {
        return if r.importance == "low" {
            Decision::new("skipped", Some(r.category.clone()), "low")
        } else {
            Decision::new("pending", Some(r.category.clone()), "normal")
        };
    }
    if !keep && (m.bulk || m.labels.iter().any(|l| cfg.skip_categories.contains(l))) {
        return Decision::new("skipped", Some(MAIL_NEWSLETTER.into()), "low");
    }
    Decision::new("pending", None, "normal")
}

/// Routing data kept with a message so it can be sorted again without the network.
pub fn routing_json(m: &Meta) -> String {
    serde_json::json!({"dt": m.delivered_to, "list": m.list_id, "cc": m.cc, "bulk": m.bulk}).to_string()
}

/// Rebuild what the sorting needs from a stored row.
pub fn meta_from_row(from: &str, to: &str, subject: &str, labels: &str, routing: &str) -> Meta {
    let r: serde_json::Value = serde_json::from_str(routing).unwrap_or_default();
    Meta {
        from: from.into(),
        to: to.into(),
        subject: subject.into(),
        labels: labels.split(',').filter(|l| !l.is_empty()).map(String::from).collect(),
        cc: r["cc"].as_str().unwrap_or_default().into(),
        delivered_to: r["dt"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect(),
        list_id: r["list"].as_str().unwrap_or_default().into(),
        bulk: r["bulk"].as_bool().unwrap_or(false),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{MailCategory, MailWatch};

    fn cfg() -> MailConfig {
        let mut c = MailConfig {
            ignore: vec!["attendance.example".into()],
            ignore_subjects: vec!["Émargement".into()],
            ..Default::default()
        };
        c.categories = vec![
            MailCategory { id: "courses".into(), description: "my courses".into(), minimal: false, suggest: true },
            MailCategory { id: "school".into(), description: "school news".into(), minimal: false, suggest: true },
        ];
        c.rules = vec![
            MailRule { category: "courses".into(), subject_prefix: vec!["[ab12]".into()], ..Default::default() },
            MailRule {
                category: "school".into(),
                delivered_to: vec!["relay.example.edu".into()],
                ..Default::default()
            },
        ];
        c.watch = vec![MailWatch {
            name: "employer".into(),
            from: vec!["corp.example".into()],
            except: vec!["[council]".into(), "council-platform".into()],
            summary_mode: "local".into(),
        }];
        c
    }

    fn m(from: &str, subject: &str) -> Meta {
        Meta { from: from.into(), subject: subject.into(), labels: vec!["INBOX".into()], ..Default::default() }
    }

    #[test]
    fn ignored_mail_is_not_stored() {
        let c = cfg();
        assert!(!classify(&c, &[], &[], &m("App <noreply@attendance.example>", "Sign")).store);
        assert!(!classify(&c, &[], &[], &m("x@other.example", "Rappel d'emargement")).store);
        let mut draft = m("a@b.example", "x");
        draft.labels = vec!["DRAFT".into()];
        assert!(!classify(&c, &[], &[], &draft).store);
    }

    #[test]
    fn watched_sender_alerts_except_council() {
        let c = cfg();
        let d = classify(&c, &[], &[], &m("Boss <boss@corp.example>", "Planning"));
        assert_eq!((d.status, d.alert, d.watch.as_deref(), d.keep_snippet), ("done", true, Some("employer"), false));
        let d = classify(&c, &[], &[], &m("hr@corp.example", "[COUNCIL] Ski trip"));
        assert_eq!((d.status, d.importance, d.alert), ("skipped", "low", false));
        let d = classify(&c, &[], &[], &m("news@mail.council-platform.example", "Offers"));
        assert!(d.watch.is_none(), "not a watched domain: ordinary mail");
        // Model mode: waits for the model, still an alert.
        let mut c2 = cfg();
        c2.watch[0].summary_mode = "model".into();
        let d = classify(&c2, &[], &[], &m("boss@corp.example", "Planning"));
        assert_eq!((d.status, d.alert), ("pending", true));
        // Mail sent to the employer: same category, no alert, never to the model.
        let mut sent = m("me@example.com", "Re: Planning");
        sent.labels = vec!["SENT".into()];
        sent.to = "Boss <boss@corp.example>".into();
        let d = classify(&c2, &[], &[], &sent);
        assert_eq!((d.status, d.alert, d.category.as_deref()), ("done", false, Some("employer")));
    }

    #[test]
    fn rules_win_over_bulk_detection() {
        let c = cfg();
        let mut list = m("teacher@example.edu", "Re: [AB12] Exam room");
        list.bulk = true;
        list.list_id = "<ab12.lists.example.edu>".into();
        let d = classify(&c, &[], &[], &list);
        assert_eq!((d.status, d.category.as_deref()), ("pending", Some("courses")));
        let mut fwd = m("office@example.edu", "Campus news");
        fwd.delivered_to = vec!["me@example.com".into(), "me@relay.example.edu".into()];
        assert_eq!(classify(&c, &[], &[], &fwd).category.as_deref(), Some("school"));
        let mut promo = m("shop@store.example", "Sale");
        promo.labels.push("CATEGORY_PROMOTIONS".into());
        let d = classify(&c, &[], &[], &promo);
        assert_eq!((d.status, d.category.as_deref(), d.importance), ("skipped", Some("newsletter"), "low"));
    }

    #[test]
    fn learned_rules_apply_low_keep_and_category() {
        let c = cfg();
        let low = Learned {
            kind: "sender".into(),
            value: "news@club.example".into(),
            importance: Some("low".into()),
            category: None,
        };
        let d = classify(&c, &[], &[low], &m("Club <News@club.example>", "Hello"));
        assert_eq!((d.status, d.importance), ("skipped", "low"));
        let keep = Learned {
            kind: "subject".into(),
            value: "weekly digest".into(),
            importance: Some("normal".into()),
            category: None,
        };
        let mut bulk = m("digest@site.example", "Your Weekly Digest");
        bulk.bulk = true;
        assert_eq!(classify(&c, &[], &[keep], &bulk).status, "pending", "keep beats bulk");
        let cat = Learned {
            kind: "sender".into(),
            value: "a@b.example".into(),
            importance: None,
            category: Some("school".into()),
        };
        assert_eq!(classify(&c, &[], &[cat], &m("a@b.example", "x")).category.as_deref(), Some("school"));
    }

    #[test]
    fn sensitive_keeps_no_snippet() {
        let d = classify(&cfg(), &["doc@clinic.example".into()], &[], &m("doc@clinic.example", "Results"));
        assert_eq!((d.status, d.keep_snippet), ("sensitive", false));
    }

    #[test]
    fn helpers() {
        assert_eq!(address("Alice Martin <Alice@Example.ORG>"), "alice@example.org");
        assert_eq!(addresses("a@x.org, B <b@y.org>"), vec!["a@x.org", "b@y.org"]);
        assert!(rule_matches("example.org", "a@mail.example.org"));
        assert!(!rule_matches("example.org", "a@badexample.org"));
        assert!(rule_matches("@example.org", "a@example.org"));
        assert!(!rule_matches("a@example.org", "b@example.org"));
        assert_eq!(bare_subject("RE: Fwd: TR : [AB12] Salle"), "[ab12] salle");
        let meta =
            Meta { delivered_to: vec!["x@y.org".into()], list_id: "<l>".into(), bulk: true, ..Default::default() };
        let back = meta_from_row("f", "t", "s", "INBOX,SENT", &routing_json(&meta));
        assert_eq!(
            (back.delivered_to, back.list_id, back.bulk, back.labels.len()),
            (vec!["x@y.org".to_string()], "<l>".to_string(), true, 2)
        );
    }
}
