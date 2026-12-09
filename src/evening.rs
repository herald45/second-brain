//! Evening recap (`autonomy.evening_time`): what came in today, what changed in the
//! calendars, tomorrow and what to prepare. Built from the database only, never by the
//! model: mail appears through its stored summary (watched senders in `local` mode keep
//! sender and subject only, sensitive mail is left out).

use crate::brain::Brain;
use crate::util::{atomic_write, parse_ts, truncate_chars, ts};
use anyhow::Result;
use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use rusqlite::params;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Days ahead covered by "to prepare".
const PREPARE_DAYS: i64 = 3;

/// change, title, old start, new start, account, calendar
type ChangeRow = (String, String, Option<String>, Option<String>, String, String);
/// title, location, start, end, all day, account, calendar
type EventRow = (String, Option<String>, String, String, bool, String, String);

struct L {
    fr: bool,
}

impl L {
    fn t<'a>(&self, fr: &'a str, en: &'a str) -> &'a str {
        if self.fr { fr } else { en }
    }
    fn day(&self, d: NaiveDate) -> String {
        if !self.fr {
            return d.format("%A %d %B").to_string();
        }
        const DAYS: [&str; 7] = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"];
        const MONTHS: [&str; 12] = [
            "janvier",
            "février",
            "mars",
            "avril",
            "mai",
            "juin",
            "juillet",
            "août",
            "septembre",
            "octobre",
            "novembre",
            "décembre",
        ];
        format!("{} {} {}", DAYS[d.weekday().num_days_from_monday() as usize], d.day(), MONTHS[d.month0() as usize])
    }
}

/// The day's batch with the model: changed journals, then mail (sync and sorting).
/// Incremental: unchanged files and mail already read cost nothing. Messages are short
/// counts, never mail content.
pub fn batch(brain: &Brain) -> Result<(crate::ingest::IngestReport, Vec<String>)> {
    if brain.cfg.mail.enabled && !crate::mail::mail_accounts(brain).is_empty() {
        let apis = crate::mail::connect_all(brain)?;
        batch_with(brain, Some(&|id| apis.get(id).map(|g| g.as_ref())), true)
    } else {
        batch_with(brain, None, true)
    }
}

/// [`batch`] with the mailboxes given (None: no mail).
pub fn batch_with(
    brain: &Brain,
    mail: Option<&crate::mail::MailboxFor<'_>>,
    write_drafts: bool,
) -> Result<(crate::ingest::IngestReport, Vec<String>)> {
    pass(brain, mail, write_drafts).map(|(r, m, _)| (r, m))
}

/// The evening pass. `write_drafts`: write the mail and LinkedIn replies here, in one
/// call (the daemon). Without it (`sb bye`), nothing is written and the LinkedIn items
/// come back, for the routine's single drafts call (`crate::compose`).
pub fn pass(
    brain: &Brain,
    mail: Option<&crate::mail::MailboxFor<'_>>,
    write_drafts: bool,
) -> Result<(crate::ingest::IngestReport, Vec<String>, Vec<crate::linkedin::network::DraftItem>)> {
    let mut msgs = vec![];
    let rep = crate::ingest::ingest_all(brain)?;
    if rep.files_changed > 0 || rep.llm_calls > 0 {
        msgs.push(format!("Evening pass: {} journal file(s), {} model call(s)", rep.files_changed, rep.llm_calls));
    }
    // LinkedIn (no model call here): conversations waiting for a reply join the mail
    // replies in the same draft call below.
    let (li_msgs, li_items) = crate::linkedin::network::evening(brain, crate::mail::drafts::WRITE_BATCH);
    msgs.extend(li_msgs);
    let mut li_items = Some(li_items);
    if let Some(api_for) = mail
        && brain.cfg.mail.enabled
    {
        for id in crate::mail::mail_accounts(brain) {
            let Some(api) = api_for(&id) else { continue };
            if crate::mail::sync_account(brain, &id, api).is_err() {
                msgs.push(format!("Evening pass: mail sync of {id} failed (will retry)"));
            }
        }
        let p = crate::mail::process_pending(brain, api_for)?;
        if p.processed > 0 {
            msgs.push(format!(
                "Evening pass: {} mail(s) sorted, {} model call(s), {} suggestion(s)",
                p.processed, p.llm_calls, p.suggestions
            ));
        }
        // Replies asked by that sorting (or left by an earlier pass): written in one
        // call, then created as drafts, never sent.
        if !write_drafts {
            return Ok((rep, msgs, li_items.take().unwrap_or_default()));
        }
        let w = crate::mail::drafts::write_pending(brain, api_for, &li_items.take().unwrap_or_default())?;
        if w.llm_calls > 0 {
            msgs.push(format!("Evening pass: {} reply draft(s) written, {} model call(s)", w.written, w.llm_calls));
        }
        msgs.extend(w.warnings.into_iter().map(|x| format!("Evening pass: {x}")));
        let d = crate::mail::drafts::push_pending(brain, api_for)?;
        if d.created + d.failed > 0 {
            msgs.push(format!("Evening pass: {} reply draft(s) created in Gmail, {} failed", d.created, d.failed));
        }
    }
    if !write_drafts {
        return Ok((rep, msgs, li_items.unwrap_or_default()));
    }
    if let Some(items) = li_items.filter(|i| !i.is_empty()) {
        let none = |_: &str| -> Option<&dyn crate::mail::gmail::MailApi> { None };
        let w = crate::mail::drafts::write_pending(brain, &none, &items)?;
        if w.llm_calls > 0 {
            msgs.push(format!(
                "Evening pass: {} LinkedIn reply draft(s) written, {} model call(s)",
                w.written, w.llm_calls
            ));
        }
        msgs.extend(w.warnings.into_iter().map(|x| format!("Evening pass: {x}")));
    }
    Ok((rep, msgs, vec![]))
}

/// "mardi 8 décembre" (or "Tuesday 08 December"), as in the recap title.
pub fn day_label(brain: &Brain, d: NaiveDate) -> String {
    L { fr: brain.cfg.language.to_lowercase().starts_with("fr") }.day(d)
}

/// Path of the recap of `date`.
pub fn path(brain: &Brain, date: NaiveDate) -> PathBuf {
    brain.vault().join(format!("summaries/evening/{date}.md"))
}

/// Write the recap of `date` and return it.
pub fn generate(brain: &Brain, date: NaiveDate) -> Result<(PathBuf, String)> {
    let md = render(brain, date)?;
    let p = path(brain, date);
    atomic_write(&p, &md)?;
    Ok((p, md))
}

pub fn render(brain: &Brain, date: NaiveDate) -> Result<String> {
    let l = L { fr: brain.cfg.language.to_lowercase().starts_with("fr") };
    let (start, end) = (brain.day_start(date), brain.day_start(date + Duration::days(1)));
    let tomorrow = date + Duration::days(1);
    let mut md = format!("# {} - {}\n", l.t("Récap du soir", "Evening recap"), l.day(date));

    mail_section(brain, &l, start, end, &mut md)?;
    calendar_section(brain, &l, start, end, &mut md)?;

    md.push_str(&format!("\n## {} ({})\n", l.t("Demain", "Tomorrow"), l.day(tomorrow)));
    let events = events_of(brain, tomorrow)?;
    if events.is_empty() {
        md.push_str(&format!("- {}\n", l.t("Rien dans les agendas.", "Nothing in the calendars.")));
    }
    for e in &events {
        md.push_str(&format!("- {e}\n"));
    }

    prepare_section(brain, &l, date, &mut md)?;
    review_section(brain, &l, &mut md)?;
    Ok(md)
}

fn mail_section(brain: &Brain, l: &L, start: DateTime<Utc>, end: DateTime<Utc>, md: &mut String) -> Result<()> {
    let (s, e) = (ts(start), ts(end));
    let mut per_account: BTreeMap<String, i64> = BTreeMap::new();
    let (mut received, mut sent, mut unread) = (0, 0, 0);
    {
        let mut st = brain.conn.prepare(
            "SELECT account, direction, status, count(*) FROM messages
             WHERE received_at >= ?1 AND received_at < ?2 GROUP BY 1, 2, 3",
        )?;
        let rows = st.query_map(params![s, e], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?))
        })?;
        for row in rows {
            let (account, direction, status, n) = row?;
            if direction == "out" {
                sent += n;
                continue;
            }
            received += n;
            *per_account.entry(account).or_default() += n;
            if status == "pending" {
                unread += n;
            }
        }
    }
    md.push_str(&format!("\n## {}\n", l.t("Mails du jour", "Today's mail")));
    if received + sent == 0 {
        md.push_str(&format!("- {}\n", l.t("Aucun mail aujourd'hui.", "No mail today.")));
        return Ok(());
    }
    let by: Vec<String> = per_account.iter().map(|(a, n)| format!("{a} {n}")).collect();
    let mut line = format!("- {} {received}", l.t("Reçus :", "Received:"));
    if !by.is_empty() {
        line.push_str(&format!(" ({})", by.join(", ")));
    }
    line.push_str(&format!(" · {} {sent}", l.t("envoyés :", "sent:")));
    if unread > 0 {
        line.push_str(&format!(
            " · {unread} {}",
            l.t("pas encore lus par le système (`sb mail process`)", "not read by the system yet (`sb mail process`)")
        ));
    }
    md.push_str(&line);
    md.push('\n');

    // Read and important. Watched senders go to the alerts, sensitive mail stays out.
    let mut st = brain.conn.prepare(
        "SELECT COALESCE(category,'other'), summary, action, action_due FROM messages
         WHERE received_at >= ?1 AND received_at < ?2 AND direction='in' AND status='done'
           AND importance='normal' AND watch IS NULL AND sensitive=0 AND summary IS NOT NULL
           AND COALESCE(category,'') <> 'newsletter'
         ORDER BY action_due IS NULL, action_due, received_at LIMIT 30",
    )?;
    let rows: Vec<(String, String, Option<String>, Option<String>)> = st
        .query_map(params![s, e], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    if !rows.is_empty() {
        md.push_str(&format!("- {}\n", l.t("Importants :", "Important:")));
    }
    for (cat, sum, act, due) in rows {
        let mut line = format!("  - [{cat}] {}", truncate_chars(&sum, 160));
        if let Some(a) = act.filter(|a| !a.is_empty()) {
            line.push_str(&format!(" → {}", truncate_chars(&a, 100)));
            if let Some(d) = due.as_deref().and_then(crate::util::parse_date) {
                line.push_str(&format!(" ({} {})", l.t("pour le", "by"), d.format("%d/%m")));
            }
        }
        md.push_str(&line);
        md.push('\n');
    }

    let alerts = crate::mail::alert_lines(brain, start)?;
    if !alerts.is_empty() {
        md.push_str(&format!("\n## {}\n", l.t("Alertes", "Alerts")));
        for a in alerts {
            md.push_str(&format!("- {a}\n"));
        }
    }
    Ok(())
}

fn calendar_section(brain: &Brain, l: &L, start: DateTime<Utc>, end: DateTime<Utc>, md: &mut String) -> Result<()> {
    let mut st = brain.conn.prepare(
        "SELECT change, title, old_start, new_start, account, calendar FROM cal_changes
         WHERE seen_at >= ?1 AND seen_at < ?2 ORDER BY seen_at",
    )?;
    let changes: Vec<ChangeRow> = st
        .query_map(params![ts(start), ts(end)], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    md.push_str(&format!("\n## {}\n", l.t("Agenda : changements du jour", "Calendar: today's changes")));
    if changes.is_empty() {
        md.push_str(&format!("- {}\n", l.t("Aucun changement.", "No change.")));
    }
    let when = |s: &Option<String>| {
        s.as_deref().and_then(|v| parse_ts(v).ok()).map(|t| brain.local(t).format("%d/%m %H:%M").to_string())
    };
    for (change, title, old, new, account, calendar) in changes {
        let what = match change.as_str() {
            "new" => l.t("nouveau", "new"),
            "moved" => l.t("déplacé", "moved"),
            "renamed" => l.t("renommé", "renamed"),
            _ => l.t("annulé", "cancelled"),
        };
        let mut line = format!("- {what} · {} [{account}/{calendar}]", truncate_chars(&title, 100));
        match (when(&old), when(&new)) {
            (Some(o), Some(n)) if change == "moved" => line.push_str(&format!(" · {o} → {n}")),
            (_, Some(n)) => line.push_str(&format!(" · {n}")),
            (Some(o), None) => line.push_str(&format!(" · {o}")),
            _ => {}
        }
        md.push_str(&line);
        md.push('\n');
    }
    Ok(())
}

/// Events of the configured calendars on `date`, as "HH:MM-HH:MM title [account/calendar]".
pub fn events_of(brain: &Brain, date: NaiveDate) -> Result<Vec<String>> {
    let fr = brain.cfg.language.to_lowercase().starts_with("fr");
    let (start, end) = (brain.day_start(date), brain.day_start(date + Duration::days(1)));
    let mut st = brain.conn.prepare(
        "SELECT title, location, start, end, all_day, account, calendar FROM cal_events
         WHERE start < ?2 AND end > ?1 ORDER BY all_day DESC, start",
    )?;
    let rows: Vec<EventRow> = st
        .query_map(params![ts(start), ts(end)], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut out = vec![];
    for (title, location, s, e, all_day, account, calendar) in rows {
        let hours = if all_day {
            if fr { "journée".to_string() } else { "all day".to_string() }
        } else {
            match (parse_ts(&s), parse_ts(&e)) {
                (Ok(s), Ok(e)) => format!("{}-{}", brain.local(s).format("%H:%M"), brain.local(e).format("%H:%M")),
                _ => continue,
            }
        };
        let mut line = format!("{hours} {}", truncate_chars(&title, 100));
        if let Some(loc) = location.filter(|x| !x.is_empty()) {
            line.push_str(&format!(" · {}", truncate_chars(loc.lines().next().unwrap_or(""), 60)));
        }
        line.push_str(&format!(" [{account}/{calendar}]"));
        out.push(line);
    }
    Ok(out)
}

fn prepare_section(brain: &Brain, l: &L, date: NaiveDate, md: &mut String) -> Result<()> {
    let until = date + Duration::days(PREPARE_DAYS);
    let mut lines: Vec<(String, String)> = vec![];
    {
        let mut st = brain.conn.prepare(
            "SELECT t.id, t.title, t.due, e.name FROM tasks t LEFT JOIN entities e ON e.id = t.project_id
             WHERE t.status='open' AND t.kind='task' AND t.due IS NOT NULL AND t.due <= ?1 ORDER BY t.due",
        )?;
        let rows = st.query_map(params![until.to_string()], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<String>>(3)?))
        })?;
        for row in rows {
            let (id, title, due, project) = row?;
            let late = due.as_str() < date.to_string().as_str();
            let mut line = format!("#{id} {}", truncate_chars(&title, 100));
            if let Some(p) = project {
                line.push_str(&format!(" [{p}]"));
            }
            if late {
                line.push_str(&format!(" · {}", l.t("en retard", "overdue")));
            }
            lines.push((due, line));
        }
    }
    {
        // Mail actions not decided yet: an accepted suggestion is a task above, a rejected one
        // is not wanted.
        let mut st = brain.conn.prepare(
            "SELECT COALESCE(category,'other'), action, action_due FROM messages m
             WHERE action_due > ?1 AND action_due <= ?2 AND action IS NOT NULL AND action <> ''
               AND importance='normal' AND watch IS NULL AND sensitive=0
               AND NOT EXISTS (SELECT 1 FROM mail_suggestions s
                               WHERE s.message_id = m.id AND s.status IN ('accepted','rejected'))
             ORDER BY action_due",
        )?;
        let rows = st.query_map(params![date.to_string(), until.to_string()], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
        })?;
        let mut seen = std::collections::HashSet::new();
        for row in rows {
            let (cat, action, due) = row?;
            if seen.insert((due.clone(), action.to_lowercase())) {
                lines.push((due, format!("{} [{cat}] ({})", truncate_chars(&action, 100), l.t("mail", "mail"))));
            }
        }
    }
    lines.sort();
    md.push_str(&format!(
        "\n## {} ({} {PREPARE_DAYS} {})\n",
        l.t("À préparer", "To prepare"),
        l.t("prochains", "next"),
        l.t("jours", "days")
    ));
    if lines.is_empty() {
        md.push_str(&format!("- {}\n", l.t("Rien d'urgent.", "Nothing urgent.")));
    }
    for (due, line) in lines {
        let d = crate::util::parse_date(&due).map(|d| d.format("%d/%m").to_string()).unwrap_or(due);
        md.push_str(&format!("- {d} · {line}\n"));
    }
    Ok(())
}

fn review_section(brain: &Brain, l: &L, md: &mut String) -> Result<()> {
    let one = |sql: &str| -> Result<i64> { Ok(brain.conn.query_row(sql, [], |r| r.get(0))?) };
    let sugg = one("SELECT count(*) FROM mail_suggestions WHERE status='pending'")?;
    let doubts = one("SELECT count(*) FROM messages WHERE importance='doubt' AND status='done'")?;
    let props = one("SELECT count(*) FROM cal_proposals WHERE status='pending'")?;
    if sugg + doubts + props == 0 {
        return Ok(());
    }
    md.push_str(&format!("\n## {}\n", l.t("À valider", "To validate")));
    if sugg + doubts > 0 {
        md.push_str(&format!(
            "- {sugg} {} · {doubts} {} · `sb mail review`\n",
            l.t("suggestion(s) tirée(s) des mails", "suggestion(s) from mail"),
            l.t("mail(s) peut-être sans importance", "mail(s) maybe unimportant")
        ));
    }
    if props > 0 {
        md.push_str(&format!(
            "- {props} {} · `sb agenda review`\n",
            l.t("proposition(s) d'agenda", "calendar proposal(s)")
        ));
    }
    Ok(())
}
