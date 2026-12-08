//! Themes you declare, and the `theme:` / `liens:` headers of vault notes.
//!
//! `vault/contexte/themes.md` holds the hierarchy as an indented list: top level = grand
//! theme (area), below = themes and sub-themes ("fait partie de"). `(sensible)` after a name
//! marks it and everything under it as sensitive: one node, minimal summary. While that file
//! exists the model never creates a theme: an unknown one becomes a proposal, created only
//! when you accept it (it is then written into themes.md).
//!
//! Each entity note carries `theme:` (where it belongs) and `liens:` (related items, `;`
//! between names) in its header. Second Brain writes them; when you change them in the file,
//! your version wins at the next pass. A journal file may carry `theme:` too: what was learned
//! from it is attached to that theme. With themes.md, the headers make these edges
//! recomputable from the vault alone (`sb graph --rebuild`).

use crate::Brain;
use crate::db::{kv_get, kv_set};
use crate::memory::{self, ApplyStats, Item, find_entity, link_why};
use crate::util::{norm_name, sha256_hex, ts};
use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;

pub const THEMES_FILE: &str = "contexte/themes.md";
/// Upward links ("fait partie de"), most specific first.
pub const UP: &[&str] = &["in_theme", "in_area", "part_of", "for_project", "used_in"];
const HUB_KINDS: &[&str] = &["area", "theme", "project", "goal"];

#[derive(Debug, Clone, PartialEq)]
pub struct Decl {
    pub name: String,
    pub parent: Option<String>,
    pub depth: usize,
    pub sensitive: bool,
}

fn strip_sensitive(name: &str) -> (String, bool) {
    let lower = name.to_lowercase();
    for mark in ["(sensible)", "(sensitive)"] {
        if let Some(i) = lower.find(mark) {
            let mut n = name.to_string();
            n.replace_range(i..i + mark.len(), "");
            return (n.trim().to_string(), true);
        }
    }
    (name.trim().to_string(), false)
}

fn clean_name(s: &str) -> String {
    s.trim().trim_start_matches("[[").trim_end_matches("]]").trim().trim_matches('"').trim().to_string()
}

/// Parse the indented list. Lines that are not list items (title, comments) are ignored.
pub fn parse_themes(text: &str) -> Vec<Decl> {
    let mut out: Vec<Decl> = vec![];
    // (indent, name, sensitive) of the current branch.
    let mut stack: Vec<(usize, String, bool)> = vec![];
    for raw in text.lines() {
        let indent: usize = raw.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { 4 } else { 1 }).sum();
        let line = raw.trim();
        let Some(item) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) else { continue };
        let (name, mark) = strip_sensitive(item);
        let name = clean_name(&name);
        if name.is_empty() {
            continue;
        }
        while stack.last().is_some_and(|(i, _, _)| *i >= indent) {
            stack.pop();
        }
        let parent = stack.last().map(|(_, n, _)| n.clone());
        let sensitive = mark || stack.last().is_some_and(|(_, _, s)| *s);
        out.push(Decl { name: name.clone(), parent, depth: stack.len(), sensitive });
        stack.push((indent, name, sensitive));
    }
    out
}

/// Themes are declared (themes.md exists): the model only proposes.
pub fn declared(conn: &Connection) -> Result<bool> {
    Ok(kv_get(conn, "themes_declared")?.as_deref() == Some("1"))
}

fn hub(conn: &Connection, name: &str) -> Result<Option<(i64, String, String)>> {
    let Some((id, kind)) = find_entity(conn, name)? else { return Ok(None) };
    if !HUB_KINDS.contains(&kind.as_str()) {
        return Ok(None);
    }
    let canonical: String = conn.query_row("SELECT name FROM entities WHERE id=?1", [id], |r| r.get(0))?;
    Ok(Some((id, kind, canonical)))
}

/// Read themes.md into the database when it changed (or always with `force`).
/// Returns how many themes are declared.
pub fn sync_declared(brain: &Brain, force: bool) -> Result<usize> {
    let conn = &brain.conn;
    let path = brain.vault().join(THEMES_FILE);
    let Ok(text) = std::fs::read_to_string(&path) else {
        kv_set(conn, "themes_declared", "0")?;
        return Ok(0);
    };
    let hash = sha256_hex(&text);
    let decls = parse_themes(&text);
    if !force && declared(conn)? && kv_get(conn, "themes_hash")?.as_deref() == Some(hash.as_str()) {
        return Ok(decls.len());
    }
    let tx = conn.unchecked_transaction()?;
    tx.execute("UPDATE theme_meta SET declared=0", [])?;
    let mut ids: HashMap<String, i64> = HashMap::new();
    let mut st = ApplyStats::default();
    for d in &decls {
        let want = if d.depth == 0 { "area" } else { "theme" };
        let id = match find_entity(&tx, &d.name)? {
            Some((id, kind)) if HUB_KINDS.contains(&kind.as_str()) => {
                // Declared at the top: a grand theme. A project stays a project.
                if kind != want && (kind == "area" || kind == "theme") {
                    tx.execute("UPDATE entities SET kind=?2, dirty=1 WHERE id=?1", params![id, want])?;
                }
                tx.execute("UPDATE entities SET status='active' WHERE id=?1", [id])?;
                id
            }
            Some((id, _)) => {
                tx.execute("UPDATE entities SET kind=?2, status='active', dirty=1 WHERE id=?1", params![id, want])?;
                id
            }
            None => memory::ensure_entity(&tx, want, &d.name, &mut st)?,
        };
        ids.insert(norm_name(&d.name), id);
        let parent = d.parent.as_ref().and_then(|p| ids.get(&norm_name(p)).copied());
        tx.execute("DELETE FROM links WHERE src=?1 AND relation IN ('part_of','in_theme','in_area')", [id])?;
        if let Some(p) = parent {
            link_why(&tx, id, p, "part_of", None, None)?;
        }
        tx.execute(
            "INSERT INTO theme_meta(entity_id, sensitive, declared) VALUES (?1, ?2, 1)
             ON CONFLICT(entity_id) DO UPDATE SET sensitive=excluded.sensitive, declared=1",
            params![id, d.sensitive],
        )?;
        tx.execute("UPDATE entities SET dirty=1 WHERE id=?1", [id])?;
        tx.execute(
            "UPDATE theme_proposals SET status='accepted' WHERE norm=?1 AND status='open'",
            [norm_name(&d.name)],
        )?;
    }
    kv_set(&tx, "themes_hash", &hash)?;
    kv_set(&tx, "themes_declared", "1")?;
    tx.commit()?;
    Ok(decls.len())
}

fn propose(conn: &Connection, name: &str, parent: Option<&str>) -> Result<()> {
    let name = clean_name(name);
    if name.is_empty() {
        return Ok(());
    }
    conn.execute(
        "INSERT INTO theme_proposals(name, norm, parent, created_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(norm) DO UPDATE SET seen = seen + 1, parent = coalesce(theme_proposals.parent, excluded.parent)",
        params![name, norm_name(&name), parent, ts(chrono::Utc::now())],
    )?;
    Ok(())
}

/// Known hub name, else a proposal and nothing.
fn resolve(conn: &Connection, name: &Option<String>, parent: Option<&str>) -> Result<Option<String>> {
    let Some(n) = name else { return Ok(None) };
    match hub(conn, n)? {
        Some((_, _, canonical)) => Ok(Some(canonical)),
        None => {
            propose(conn, n, parent)?;
            Ok(None)
        }
    }
}

/// Before items are applied: with declared themes, unknown areas/themes are proposed, never created.
pub fn gate(conn: &Connection, items: &[Item]) -> Result<Vec<Item>> {
    if !declared(conn)? {
        return Ok(items.to_vec());
    }
    let mut out = Vec::with_capacity(items.len());
    for it in items {
        let mut it = it.clone();
        match &mut it {
            Item::Knowledge { area, theme, .. }
            | Item::Idea { area, theme, .. }
            | Item::Resource { area, theme, .. } => {
                let a = resolve(conn, area, None)?;
                let t = resolve(conn, theme, a.as_deref().or(area.as_deref()))?;
                *area = a;
                *theme = t;
            }
            _ => {}
        }
        out.push(it);
    }
    Ok(out)
}

pub fn proposals(conn: &Connection) -> Result<Vec<Value>> {
    let mut st = conn.prepare(
        "SELECT id, name, parent, seen, created_at FROM theme_proposals WHERE status='open' ORDER BY seen DESC, id LIMIT 50",
    )?;
    let rows = st
        .query_map([], |r| {
            Ok(json!({"id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "parent": r.get::<_, Option<String>>(2)?,
                      "seen": r.get::<_, i64>(3)?, "created_at": r.get::<_, String>(4)?}))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Add `name` to themes.md under `parent` (end of its branch), or at the top level.
pub fn insert_line(text: &str, name: &str, parent: Option<&str>) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let indent_of =
        |l: &str| -> usize { l.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { 4 } else { 1 }).sum() };
    let is_item = |l: &str| l.trim_start().starts_with("- ") || l.trim_start().starts_with("* ");
    let target = parent.and_then(|p| {
        let want = norm_name(p);
        lines
            .iter()
            .position(|l| is_item(l) && norm_name(&clean_name(&strip_sensitive(&l.trim_start()[2..]).0)) == want)
    });
    match target {
        Some(i) => {
            let base = indent_of(&lines[i]);
            let mut end = i + 1;
            while end < lines.len() && (lines[end].trim().is_empty() || indent_of(&lines[end]) > base) {
                if lines[end].trim().is_empty() && lines.get(end + 1).is_none_or(|n| indent_of(n) <= base) {
                    break;
                }
                end += 1;
            }
            lines.insert(end, format!("{}- {name}", " ".repeat(base + 2)));
        }
        None => {
            while lines.last().is_some_and(|l| l.trim().is_empty()) {
                lines.pop();
            }
            lines.push(format!("- {name}"));
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// Accept a proposal: written into themes.md, then created.
pub fn accept(brain: &Brain, id: i64) -> Result<Value> {
    let (name, parent): (String, Option<String>) = brain
        .conn
        .query_row("SELECT name, parent FROM theme_proposals WHERE id=?1 AND status='open'", [id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()?
        .context("unknown or already handled proposal")?;
    let path = brain.vault().join(THEMES_FILE);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|_| "# Thèmes\n\n".into());
    let declared_parent =
        parent.as_deref().filter(|p| parse_themes(&text).iter().any(|d| norm_name(&d.name) == norm_name(p)));
    crate::util::atomic_write(&path, &insert_line(&text, &name, declared_parent))?;
    brain.conn.execute("UPDATE theme_proposals SET status='accepted' WHERE id=?1", [id])?;
    sync_declared(brain, true)?;
    crate::actions::log(&brain.conn, "user", "theme_accepted", &format!("theme {name} added to {THEMES_FILE}"), None)?;
    crate::notes::regenerate_dirty(brain)?;
    Ok(json!({"name": name, "parent": declared_parent}))
}

pub fn reject(brain: &Brain, id: i64) -> Result<()> {
    let n = brain.conn.execute("UPDATE theme_proposals SET status='rejected' WHERE id=?1 AND status='open'", [id])?;
    if n == 0 {
        bail!("unknown or already handled proposal");
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Note headers

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Fm {
    pub theme: Option<String>,
    pub liens: Option<Vec<String>>,
}

fn frontmatter(text: &str) -> Option<(usize, usize)> {
    let body = text.strip_prefix("---\n")?;
    let end = body.find("\n---")?;
    Some((4, 4 + end + 1))
}

fn names(v: &str) -> Vec<String> {
    let v = v.trim().trim_start_matches('[').trim_end_matches(']');
    let sep = if v.contains(';') { ';' } else { ',' };
    v.split(sep).map(clean_name).filter(|s| !s.is_empty()).collect()
}

pub fn read_fm(text: &str) -> Fm {
    let Some((a, b)) = frontmatter(text) else { return Fm::default() };
    let mut fm = Fm::default();
    for line in text[a..b].lines() {
        if let Some(v) = line.strip_prefix("theme:") {
            let v = clean_name(v);
            fm.theme = (!v.is_empty()).then_some(v);
        } else if let Some(v) = line.strip_prefix("liens:") {
            fm.liens = Some(names(v));
        }
    }
    fm
}

/// Set (or clear) `theme:` and `liens:` in the header, keeping every other line.
pub fn set_fm(text: &str, theme: Option<&str>, liens: &[String]) -> String {
    let mut keys = String::new();
    if let Some(t) = theme {
        keys.push_str(&format!("theme: {t}\n"));
    }
    if !liens.is_empty() {
        keys.push_str(&format!("liens: {}\n", liens.join("; ")));
    }
    match frontmatter(text) {
        Some((a, b)) => {
            let kept: String = text[a..b]
                .lines()
                .filter(|l| !l.starts_with("theme:") && !l.starts_with("liens:"))
                .map(|l| format!("{l}\n"))
                .collect();
            format!("---\n{kept}{keys}{}", &text[b..])
        }
        None if keys.is_empty() => text.to_string(),
        None => format!("---\n{keys}---\n{text}"),
    }
}

/// Current place and related items of an entity, as names.
fn current(conn: &Connection, id: i64) -> Result<(Option<String>, Vec<String>)> {
    let theme: Option<String> = conn
        .query_row(
            "SELECT e.name FROM links l JOIN entities e ON e.id=l.dst AND e.status='active'
             WHERE l.src=?1 AND l.relation IN ('in_theme','in_area','part_of')
             ORDER BY CASE l.relation WHEN 'in_theme' THEN 0 WHEN 'in_area' THEN 1 ELSE 2 END LIMIT 1",
            [id],
            |r| r.get(0),
        )
        .optional()?;
    let mut st = conn.prepare(
        "SELECT DISTINCT e.name FROM links l JOIN entities e ON e.status='active' AND e.id = CASE WHEN l.src=?1 THEN l.dst ELSE l.src END
         WHERE (l.src=?1 OR l.dst=?1) AND l.relation='related' ORDER BY e.name",
    )?;
    let liens = st.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok((theme, liens))
}

fn is_declared_theme(conn: &Connection, id: i64) -> Result<bool> {
    Ok(conn
        .query_row("SELECT declared FROM theme_meta WHERE entity_id=?1", [id], |r| r.get::<_, bool>(0))
        .optional()?
        .unwrap_or(false))
}

/// Put entity `id` under `name` (your header wins). Declared themes follow themes.md only.
fn apply_theme(conn: &Connection, id: i64, name: &str) -> Result<bool> {
    if is_declared_theme(conn, id)? {
        return Ok(false);
    }
    let target = match hub(conn, name)? {
        Some((t, kind, _)) => (t, kind),
        None if declared(conn)? => {
            propose(conn, name, None)?;
            return Ok(false);
        }
        None => {
            let t = memory::ensure_entity(conn, "theme", name, &mut ApplyStats::default())?;
            (t, "theme".to_string())
        }
    };
    let own: String = conn.query_row("SELECT kind FROM entities WHERE id=?1", [id], |r| r.get(0))?;
    let relation = match (own.as_str(), target.1.as_str()) {
        ("area" | "theme" | "project" | "goal", _) => "part_of",
        (_, "theme") => "in_theme",
        (_, "area") => "in_area",
        _ => "part_of",
    };
    conn.execute("DELETE FROM links WHERE src=?1 AND relation IN ('in_theme','in_area','part_of')", [id])?;
    link_why(conn, id, target.0, relation, None, None)?;
    Ok(true)
}

/// Replace the related items of `id` with `list` (names that exist; others are ignored).
fn apply_liens(conn: &Connection, id: i64, list: &[String]) -> Result<()> {
    let mut want = vec![];
    for n in list {
        if let Some((dst, _)) = find_entity(conn, n)?
            && dst != id
        {
            want.push(dst);
        }
    }
    let mut st = conn.prepare(
        "SELECT CASE WHEN src=?1 THEN dst ELSE src END FROM links WHERE (src=?1 OR dst=?1) AND relation='related'",
    )?;
    let have: Vec<i64> = st.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    for h in have.iter().filter(|h| !want.contains(h)) {
        conn.execute(
            "DELETE FROM links WHERE relation='related' AND ((src=?1 AND dst=?2) OR (src=?2 AND dst=?1))",
            params![id, h],
        )?;
    }
    for w in want.iter().filter(|w| !have.contains(w)) {
        link_why(conn, id, *w, "related", None, Some("vault"))?;
    }
    Ok(())
}

fn stored(conn: &Connection, id: i64) -> Result<Option<Fm>> {
    conn.query_row("SELECT theme, liens FROM note_fm WHERE entity_id=?1", [id], |r| {
        Ok(Fm { theme: r.get(0)?, liens: r.get::<_, Option<String>>(1)?.map(|l| names(&l)) })
    })
    .optional()
    .map_err(Into::into)
}

/// Take your edits of a note's header into the database. `force`: every value, edited or not.
pub fn import_note(brain: &Brain, id: i64, path: &Path, force: bool) -> Result<bool> {
    let Ok(text) = std::fs::read_to_string(path) else { return Ok(false) };
    let fm = read_fm(&text);
    let last = stored(&brain.conn, id)?;
    let mut changed = false;
    let edited_theme = force || last.as_ref().is_none_or(|l| l.theme != fm.theme);
    if edited_theme && let Some(t) = &fm.theme {
        changed |= apply_theme(&brain.conn, id, t)?;
    }
    let edited_liens = force
        || last.as_ref().is_none_or(|l| l.liens.clone().unwrap_or_default() != fm.liens.clone().unwrap_or_default());
    if edited_liens && let Some(l) = &fm.liens {
        apply_liens(&brain.conn, id, l)?;
        changed = true;
    }
    if changed {
        brain.conn.execute("UPDATE entities SET dirty=1 WHERE id=?1", [id])?;
    }
    Ok(changed)
}

/// Write the database's place and related items into the note's header.
pub fn export_note(brain: &Brain, id: i64, path: &Path) -> Result<()> {
    let Ok(text) = std::fs::read_to_string(path) else { return Ok(()) };
    let (theme, liens) = current(&brain.conn, id)?;
    let new = set_fm(&text, theme.as_deref(), &liens);
    if new != text {
        crate::util::atomic_write(path, &new)?;
    }
    brain.conn.execute(
        "INSERT INTO note_fm(entity_id, theme, liens) VALUES (?1, ?2, ?3)
         ON CONFLICT(entity_id) DO UPDATE SET theme=excluded.theme, liens=excluded.liens",
        params![id, theme, (!liens.is_empty()).then(|| liens.join("; "))],
    )?;
    Ok(())
}

/// Journal files with a `theme:` header: what was learned from them hangs from that theme.
fn import_journal_themes(brain: &Brain) -> Result<usize> {
    let mut st = brain.conn.prepare("SELECT id, path FROM sources WHERE path LIKE 'journal/%'")?;
    let sources: Vec<(i64, String)> =
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut n = 0;
    for (sid, rel) in sources {
        let Ok(text) = std::fs::read_to_string(brain.vault().join(&rel)) else { continue };
        let Some(theme) = read_fm(&text).theme else { continue };
        let Some((tid, _, _)) = hub(&brain.conn, &theme)? else {
            if declared(&brain.conn)? {
                propose(&brain.conn, &theme, None)?;
            }
            continue;
        };
        n += brain.conn.execute(
            "INSERT OR IGNORE INTO memory_entities(memory_id, entity_id)
             SELECT m.id, ?2 FROM memories m JOIN blocks b ON b.id=m.block_id WHERE b.source_id=?1 AND m.status='active'",
            params![sid, tid],
        )?;
    }
    Ok(n)
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct RebuildReport {
    pub themes: usize,
    pub notes: usize,
    pub journal_links: usize,
}

/// Read themes.md and every header into the database. `force`: recompute every edge the
/// vault declares (`sb graph --rebuild`), not only the edited ones.
pub fn import_all(brain: &Brain, force: bool) -> Result<RebuildReport> {
    let mut rep = RebuildReport { themes: sync_declared(brain, force)?, ..Default::default() };
    let mut st = brain.conn.prepare("SELECT id, kind, name FROM entities WHERE status='active'")?;
    let ents: Vec<(i64, String, String)> =
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
    for (id, kind, name) in ents {
        let path = crate::notes::note_path(brain, &kind, &name);
        if path.exists() && import_note(brain, id, &path, force)? {
            rep.notes += 1;
        }
    }
    rep.journal_links = import_journal_themes(brain)?;
    Ok(rep)
}

/// Top sensitive themes (not under another sensitive one): the nodes that stay visible.
pub fn sensitive_tops(conn: &Connection) -> Result<std::collections::HashSet<i64>> {
    let mut st = conn.prepare(
        "SELECT t.entity_id FROM theme_meta t WHERE t.sensitive=1 AND t.declared=1 AND NOT EXISTS (
           SELECT 1 FROM links l JOIN theme_meta p ON p.entity_id=l.dst AND p.sensitive=1 AND p.declared=1
           WHERE l.src=t.entity_id AND l.relation='part_of')",
    )?;
    let ids = st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(ids)
}

/// Ids of sensitive themes and of everything under them.
pub fn sensitive_ids(conn: &Connection) -> Result<std::collections::HashSet<i64>> {
    let mut set: std::collections::HashSet<i64> = conn
        .prepare("SELECT entity_id FROM theme_meta WHERE sensitive=1 AND declared=1")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let up = UP.iter().map(|r| format!("'{r}'")).collect::<Vec<_>>().join(",");
    let mut frontier: Vec<i64> = set.iter().copied().collect();
    let mut st = conn.prepare(&format!("SELECT src FROM links WHERE dst=?1 AND relation IN ({up})"))?;
    while let Some(id) = frontier.pop() {
        for kid in st.query_map([id], |r| r.get::<_, i64>(0))?.collect::<rusqlite::Result<Vec<_>>>()? {
            if set.insert(kid) {
                frontier.push(kid);
            }
        }
    }
    Ok(set)
}
