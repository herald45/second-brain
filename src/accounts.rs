//! Connected accounts (`[[accounts]]` in config.toml).
//!
//! Each account has an id ("perso"), a kind ("google") and the services used from
//! it ("mail", "calendar"). Every account gets its own token file in
//! `data/secrets/` (mode 600), with only the scopes its services need:
//! - `mail`: `gmail.readonly` (read only: no sending, no deletion, no labels);
//! - `calendar`: `calendar.freebusy` (busy times only, no titles) and the list of
//!   calendars (names), plus, following its `[[calendars]]` entries,
//!   `calendar.events.readonly` (one keeps titles) or `calendar.events` (one has
//!   `edit = true`: create, move and cancel events).
//!
//! The Google OAuth client is shared with `sb calendar auth`
//! (`data/secrets/google_client.json`). Other kinds (Discord, Slack…) plug in here.

use crate::actions;
use crate::brain::Brain;
use crate::calendar::{self, Google};
use crate::config::{AccountConfig, CalendarSource};
use anyhow::{Context, Result, bail};
use std::path::PathBuf;

pub const GMAIL_READONLY: &str = "https://www.googleapis.com/auth/gmail.readonly";
pub const FREEBUSY: &str = "https://www.googleapis.com/auth/calendar.freebusy";
pub const CALENDAR_LIST: &str = "https://www.googleapis.com/auth/calendar.calendarlist.readonly";
pub const EVENTS_READONLY: &str = "https://www.googleapis.com/auth/calendar.events.readonly";
pub const EVENTS: &str = "https://www.googleapis.com/auth/calendar.events";

pub fn token_path(brain: &Brain, id: &str) -> PathBuf {
    brain.secrets_dir().join(format!("google_{id}.json"))
}

/// Scopes needed by the account's services and its calendars (`cals`: the
/// `[[calendars]]` entries of this account), space separated as Google wants them.
pub fn scopes(acct: &AccountConfig, cals: &[&CalendarSource]) -> String {
    let mut s = vec![];
    if acct.uses("mail") {
        s.push(GMAIL_READONLY);
    }
    if acct.uses("calendar") {
        s.push(FREEBUSY);
        s.push(CALENDAR_LIST);
        if cals.iter().any(|c| c.edit) {
            s.push(EVENTS);
        } else if cals.iter().any(|c| c.titles) {
            s.push(EVENTS_READONLY);
        }
    }
    s.join(" ")
}

fn account_scopes(brain: &Brain, acct: &AccountConfig) -> String {
    let cals: Vec<&CalendarSource> = brain.cfg.calendars_of(&acct.id).collect();
    scopes(acct, &cals)
}

/// Scopes the configuration needs that the stored token lacks (empty: none, or not connected).
pub fn missing_scopes(brain: &Brain, id: &str) -> Result<Vec<String>> {
    let acct = get(brain, id)?;
    let Some(g) = google(brain, id)? else { return Ok(vec![]) };
    Ok(account_scopes(brain, acct).split(' ').filter(|s| !s.is_empty() && !g.has_scope(s)).map(String::from).collect())
}

fn get<'a>(brain: &'a Brain, id: &str) -> Result<&'a AccountConfig> {
    brain.cfg.account(id).with_context(|| format!("unknown account '{id}' (see `sb account list`)"))
}

/// Google client of a connected account; None when it was never authorized.
pub fn google(brain: &Brain, id: &str) -> Result<Option<Google>> {
    get(brain, id)?;
    Google::open(brain, token_path(brain, id), &format!("sb account auth {id}"))
}

pub fn is_connected(brain: &Brain, id: &str) -> bool {
    token_path(brain, id).exists()
}

/// Browser consent for the account's services; stores its own token.
pub fn authorize(brain: &Brain, id: &str) -> Result<()> {
    let acct = get(brain, id)?.clone();
    let scopes = account_scopes(brain, &acct);
    if scopes.is_empty() {
        bail!("account '{id}' uses no service; set services = [\"mail\"] in config.toml");
    }
    let (client_id, secret) = match calendar::client_creds(brain) {
        Some(c) => c,
        None => calendar::setup_client(brain)?,
    };
    if acct.uses("mail") {
        println!(
            "Gmail must be enabled once in your Google Cloud project (click 'Enable' if not done):\n  \
             https://console.cloud.google.com/apis/library/gmail.googleapis.com"
        );
    }
    println!("Sign in with the Google account for '{id}'. Access asked: {}", describe(brain, &acct));
    let token = calendar::oauth_token(brain, &client_id, &secret, &scopes, "sb calendar auth --reset")?;
    let granted = token.scope.clone().unwrap_or_default();
    let missing: Vec<&str> = scopes.split(' ').filter(|s| !granted.split(' ').any(|g| g == *s)).collect();
    calendar::write_secret(&token_path(brain, id), &serde_json::to_string(&token)?)?;
    actions::log(&brain.conn, "user", "account_auth", &format!("account {id} authorized"), None)?;
    if !missing.is_empty() {
        println!(
            "note: not granted: {} (tick every box on the consent screen, then run this again).",
            missing.join(", ")
        );
    }
    println!("Account '{id}' connected. Token stored in {} (mode 600).", token_path(brain, id).display());
    Ok(())
}

/// Plain-language list of what the account's services may do.
pub fn describe(brain: &Brain, acct: &AccountConfig) -> String {
    let mut out = vec![];
    if acct.uses("mail") {
        out.push("read mail (read only)");
    }
    if acct.uses("calendar") {
        out.push("busy times and names of the calendars");
        let cals: Vec<&CalendarSource> = brain.cfg.calendars_of(&acct.id).collect();
        if cals.iter().any(|c| c.edit) {
            out.push("read and change events (only calendars marked edit = true are changed)");
        } else if cals.iter().any(|c| c.titles) {
            out.push("read events (titles, times, places)");
        }
    }
    out.join(", ")
}

/// Append a new `[[accounts]]` block to config.toml (comments and order kept).
pub fn add(brain: &Brain, acct: &AccountConfig) -> Result<()> {
    acct.validate()?;
    if brain.cfg.account(&acct.id).is_some() {
        bail!("account '{}' already exists", acct.id);
    }
    let path = brain.home.join("config.toml");
    let mut text = std::fs::read_to_string(&path).unwrap_or_default();
    text.push_str(&account_block(acct));
    // Check the whole file still parses before writing it.
    let cfg: crate::config::Config = toml::from_str(&text).context("config.toml would no longer parse")?;
    cfg.validate()?;
    crate::util::atomic_write(&path, &text)?;
    actions::log(&brain.conn, "user", "account_add", &format!("account {} added", acct.id), None)?;
    Ok(())
}

fn account_block(a: &AccountConfig) -> String {
    let services: Vec<String> = a.services.iter().map(|s| format!("\"{s}\"")).collect();
    let mut b =
        format!("\n[[accounts]]\nid = \"{}\"\nkind = \"{}\"\nservices = [{}]\n", a.id, a.kind, services.join(", "));
    if !a.label.is_empty() {
        b.push_str(&format!("label = {}\n", toml::Value::String(a.label.clone())));
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scopes_follow_services() {
        let mut a = AccountConfig { id: "x".into(), ..Default::default() };
        assert_eq!(scopes(&a, &[]), GMAIL_READONLY);
        a.services = vec!["mail".into(), "calendar".into()];
        assert_eq!(scopes(&a, &[]), format!("{GMAIL_READONLY} {FREEBUSY} {CALENDAR_LIST}"));
        let busy_only = CalendarSource { titles: false, ..Default::default() };
        assert_eq!(scopes(&a, &[&busy_only]), format!("{GMAIL_READONLY} {FREEBUSY} {CALENDAR_LIST}"));
        let read = CalendarSource::default();
        assert!(scopes(&a, &[&busy_only, &read]).ends_with(EVENTS_READONLY));
        let edit = CalendarSource { edit: true, ..Default::default() };
        let s = scopes(&a, &[&read, &edit]);
        assert!(s.ends_with(EVENTS) && !s.contains(EVENTS_READONLY));
        a.services.clear();
        assert_eq!(scopes(&a, &[&edit]), "");
    }

    #[test]
    fn appended_block_parses_after_any_section() {
        let a = AccountConfig { id: "junior".into(), label: "Asso \"JE\"".into(), ..Default::default() };
        let text = format!("[mail.projects]\n\"x.org\" = \"X\"\n{}", account_block(&a));
        let cfg: crate::config::Config = toml::from_str(&text).unwrap();
        assert_eq!(cfg.accounts, vec![a]);
        assert_eq!(cfg.mail.projects["x.org"], "X");
    }
}
