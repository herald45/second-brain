//! SQLite persistence: connection setup, schema migrations, FTS helpers, kv.

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;

/// Ordered migrations; `PRAGMA user_version` records how many were applied.
const MIGRATIONS: &[&str] = &[
    r#"
CREATE TABLE sources(
  id INTEGER PRIMARY KEY,
  path TEXT NOT NULL UNIQUE,            -- relative to the vault
  content_hash TEXT,
  entry_date TEXT,                      -- date the journal is about (YYYY-MM-DD)
  updated_at TEXT NOT NULL
);
CREATE TABLE blocks(
  id INTEGER PRIMARY KEY,
  source_id INTEGER NOT NULL REFERENCES sources(id),
  hash TEXT NOT NULL,
  text TEXT NOT NULL,
  line INTEGER NOT NULL,
  section TEXT,
  status TEXT NOT NULL CHECK(status IN ('pending','skipped','deterministic','extracted','failed')),
  present INTEGER NOT NULL DEFAULT 1,   -- 0 once the text was removed from the file (history kept)
  attempts INTEGER NOT NULL DEFAULT 0,
  first_seen TEXT NOT NULL,
  processed_at TEXT,
  UNIQUE(source_id, hash)
);
CREATE INDEX blocks_status ON blocks(status) WHERE status = 'pending';

CREATE TABLE entities(
  id INTEGER PRIMARY KEY,
  kind TEXT NOT NULL CHECK(kind IN ('concept','project','goal','idea')),
  name TEXT NOT NULL,
  norm TEXT NOT NULL UNIQUE,
  summary TEXT,
  status TEXT NOT NULL DEFAULT 'active' CHECK(status IN ('active','archived')),
  dirty INTEGER NOT NULL DEFAULT 1,     -- markdown note needs regeneration
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE memories(
  id INTEGER PRIMARY KEY,
  kind TEXT NOT NULL CHECK(kind IN ('profile','episodic','knowledge','decision','idea','goal')),
  key TEXT,                             -- profile key (e.g. productive_time)
  content TEXT NOT NULL,
  norm_hash TEXT NOT NULL,              -- dedupe key
  epistemic TEXT NOT NULL DEFAULT 'fact' CHECK(epistemic IN ('fact','experience','opinion','hypothesis')),
  occurred_on TEXT,                     -- when it happened (vs recorded_at: when written down)
  recorded_at TEXT NOT NULL,
  block_id INTEGER REFERENCES blocks(id),
  origin TEXT NOT NULL CHECK(origin IN ('deterministic','heuristic','llm','user')),
  status TEXT NOT NULL DEFAULT 'active' CHECK(status IN ('active','superseded','retracted')),
  superseded_by INTEGER REFERENCES memories(id)
);
CREATE INDEX memories_kind ON memories(kind, status);
CREATE INDEX memories_key ON memories(key) WHERE key IS NOT NULL;

CREATE TABLE memory_entities(
  memory_id INTEGER NOT NULL REFERENCES memories(id),
  entity_id INTEGER NOT NULL REFERENCES entities(id),
  PRIMARY KEY(memory_id, entity_id)
);
CREATE INDEX memory_entities_entity ON memory_entities(entity_id);

CREATE TABLE links(
  src INTEGER NOT NULL REFERENCES entities(id),
  dst INTEGER NOT NULL REFERENCES entities(id),
  relation TEXT NOT NULL,
  block_id INTEGER REFERENCES blocks(id),
  created_at TEXT NOT NULL,
  PRIMARY KEY(src, dst, relation)
);

CREATE TABLE tasks(
  id INTEGER PRIMARY KEY,
  kind TEXT NOT NULL DEFAULT 'task' CHECK(kind IN ('task','deadline')),
  title TEXT NOT NULL,
  norm TEXT NOT NULL,
  project_id INTEGER REFERENCES entities(id),
  status TEXT NOT NULL CHECK(status IN ('proposed','open','done','cancelled')),
  priority INTEGER NOT NULL DEFAULT 3 CHECK(priority BETWEEN 1 AND 4),
  due TEXT,
  estimate_min INTEGER,
  estimate_source TEXT,                 -- user | default
  block_id INTEGER REFERENCES blocks(id),
  origin TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  completed_at TEXT
);
CREATE INDEX tasks_status ON tasks(status, due);

CREATE TABLE sessions(
  id INTEGER PRIMARY KEY,
  task_id INTEGER NOT NULL REFERENCES tasks(id),
  start TEXT NOT NULL,
  end TEXT NOT NULL,
  status TEXT NOT NULL CHECK(status IN ('planned','done','missed','cancelled')),
  gcal_id TEXT,
  created_at TEXT NOT NULL
);
CREATE INDEX sessions_time ON sessions(status, start);

CREATE TABLE busy(
  id INTEGER PRIMARY KEY,
  source TEXT NOT NULL,                 -- gcal | declined | manual
  start TEXT NOT NULL,
  end TEXT NOT NULL,
  title TEXT
);

CREATE TABLE actions(
  id INTEGER PRIMARY KEY,
  ts TEXT NOT NULL,
  actor TEXT NOT NULL,                  -- user | system | llm
  kind TEXT NOT NULL,
  summary TEXT NOT NULL,
  undo TEXT,                            -- JSON UndoOp
  undone_at TEXT
);

CREATE TABLE llm_calls(
  id INTEGER PRIMARY KEY,
  ts TEXT NOT NULL,
  provider TEXT NOT NULL,
  model TEXT NOT NULL,
  purpose TEXT NOT NULL,
  input_tokens INTEGER NOT NULL,
  output_tokens INTEGER NOT NULL,
  tokens_estimated INTEGER NOT NULL,    -- 1 when provider gave no usage data
  context_tokens INTEGER NOT NULL,      -- our estimate of the prompt we built
  cost_usd REAL,                        -- API-equivalent estimate reported by the provider, not a bill
  duration_ms INTEGER NOT NULL,
  ok INTEGER NOT NULL,
  error TEXT
);

CREATE TABLE llm_cache(key TEXT PRIMARY KEY, response TEXT NOT NULL, created_at TEXT NOT NULL);
CREATE TABLE kv(key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE presented(key TEXT PRIMARY KEY, fingerprint TEXT NOT NULL, ts TEXT NOT NULL);

CREATE VIRTUAL TABLE fts USING fts5(title, body, kind UNINDEXED, tokenize='porter unicode61');
"#,
    r#"
CREATE TABLE entities_new(
  id INTEGER PRIMARY KEY,
  kind TEXT NOT NULL CHECK(kind IN ('concept','project','goal','idea','area')),
  name TEXT NOT NULL,
  norm TEXT NOT NULL UNIQUE,
  summary TEXT,
  status TEXT NOT NULL DEFAULT 'active' CHECK(status IN ('active','archived')),
  dirty INTEGER NOT NULL DEFAULT 1,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
INSERT INTO entities_new SELECT * FROM entities;
DROP TABLE entities;
ALTER TABLE entities_new RENAME TO entities;

CREATE TABLE memories_new(
  id INTEGER PRIMARY KEY,
  kind TEXT NOT NULL CHECK(kind IN ('profile','episodic','knowledge','decision','idea','goal','resource')),
  key TEXT,
  content TEXT NOT NULL,
  norm_hash TEXT NOT NULL,
  epistemic TEXT NOT NULL DEFAULT 'fact' CHECK(epistemic IN ('fact','experience','opinion','hypothesis')),
  occurred_on TEXT,
  recorded_at TEXT NOT NULL,
  block_id INTEGER REFERENCES blocks(id),
  origin TEXT NOT NULL CHECK(origin IN ('deterministic','heuristic','llm','user')),
  status TEXT NOT NULL DEFAULT 'active' CHECK(status IN ('active','superseded','retracted')),
  superseded_by INTEGER REFERENCES memories(id)
);
INSERT INTO memories_new SELECT * FROM memories;
DROP TABLE memories;
ALTER TABLE memories_new RENAME TO memories;
CREATE INDEX memories_kind ON memories(kind, status);
CREATE INDEX memories_key ON memories(key) WHERE key IS NOT NULL;
"#,
    r#"
ALTER TABLE links ADD COLUMN why TEXT;
"#,
    r#"
CREATE TABLE entities_new(
  id INTEGER PRIMARY KEY,
  kind TEXT NOT NULL CHECK(kind IN ('concept','project','goal','idea','area','theme')),
  name TEXT NOT NULL,
  norm TEXT NOT NULL UNIQUE,
  summary TEXT,
  status TEXT NOT NULL DEFAULT 'active' CHECK(status IN ('active','archived')),
  dirty INTEGER NOT NULL DEFAULT 1,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
INSERT INTO entities_new SELECT * FROM entities;
DROP TABLE entities;
ALTER TABLE entities_new RENAME TO entities;

-- LLM syntheses (day/week/month), built hierarchically.
CREATE TABLE syntheses(
  id INTEGER PRIMARY KEY,
  period TEXT NOT NULL CHECK(period IN ('day','week','month')),
  start TEXT NOT NULL,                  -- first day (YYYY-MM-DD)
  end TEXT NOT NULL,                    -- last day (inclusive)
  content TEXT NOT NULL,
  input_hash TEXT NOT NULL,             -- skip regeneration when inputs are unchanged
  created_at TEXT NOT NULL,
  UNIQUE(period, start)
);
"#,
    r#"
-- Google Tasks lists created by the app (one per project + a default one).
CREATE TABLE gtask_lists(
  key TEXT PRIMARY KEY,                 -- 'p<project id>' or 'default'
  list_id TEXT NOT NULL UNIQUE,
  name TEXT NOT NULL,
  project_id INTEGER REFERENCES entities(id)
);
-- Local task <-> Google task, with each side's change marker at the last sync.
CREATE TABLE gtasks(
  task_id INTEGER PRIMARY KEY REFERENCES tasks(id),
  list_id TEXT NOT NULL,
  gtask_id TEXT NOT NULL UNIQUE,
  local_updated TEXT NOT NULL,
  remote_updated TEXT NOT NULL
);
"#,
    r#"
-- Free-text description of a task (Markdown), synced with Google Tasks notes.
ALTER TABLE tasks ADD COLUMN notes TEXT;
"#,
    r#"
-- Messages from connected accounts (mail first). Never the body: metadata and a summary.
-- status: pending (waits for the model) | done | skipped (newsletters…) | sensitive | failed
CREATE TABLE messages(
  id INTEGER PRIMARY KEY,
  account TEXT NOT NULL,
  source TEXT NOT NULL,
  ext_id TEXT NOT NULL,
  thread_id TEXT,
  direction TEXT NOT NULL DEFAULT 'in',
  sender TEXT NOT NULL DEFAULT '',
  recipients TEXT NOT NULL DEFAULT '',
  subject TEXT NOT NULL DEFAULT '',
  received_at TEXT NOT NULL,
  labels TEXT NOT NULL DEFAULT '',
  snippet TEXT,
  status TEXT NOT NULL,
  attempts INTEGER NOT NULL DEFAULT 0,
  summary TEXT,
  project TEXT,
  sensitive INTEGER NOT NULL DEFAULT 0,
  fetched_at TEXT NOT NULL,
  processed_at TEXT,
  UNIQUE(account, source, ext_id)
);
CREATE INDEX messages_received ON messages(received_at);
CREATE INDEX messages_status ON messages(status);
"#,
    r#"
-- Mail sorting. importance: normal | low | doubt (waits for the user's answer).
-- watch: name of the watched group (alert = 1 for incoming mail of that group).
-- routing: Delivered-To / X-Original-To and List-Id, kept to re-sort without the network.
ALTER TABLE messages ADD COLUMN category TEXT;
ALTER TABLE messages ADD COLUMN importance TEXT NOT NULL DEFAULT 'normal';
ALTER TABLE messages ADD COLUMN watch TEXT;
ALTER TABLE messages ADD COLUMN alert INTEGER NOT NULL DEFAULT 0;
ALTER TABLE messages ADD COLUMN routing TEXT NOT NULL DEFAULT '';
ALTER TABLE messages ADD COLUMN action TEXT;
ALTER TABLE messages ADD COLUMN action_due TEXT;
CREATE INDEX messages_alert ON messages(alert, received_at);
-- Rules learned from the user's answers (sender address or subject fragment).
CREATE TABLE mail_rules(
  id INTEGER PRIMARY KEY,
  kind TEXT NOT NULL CHECK(kind IN ('sender','subject')),
  value TEXT NOT NULL,
  importance TEXT,
  category TEXT,
  created_at TEXT NOT NULL,
  UNIQUE(kind, value)
);
-- Tasks and dated events read in mail: nothing is created before the user accepts.
CREATE TABLE mail_suggestions(
  id INTEGER PRIMARY KEY,
  message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
  item TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'pending' CHECK(status IN ('pending','accepted','rejected')),
  created_at TEXT NOT NULL,
  decided_at TEXT
);
"#,
    r#"
-- Events of the calendars listed in [[calendars]] with titles = true, over a
-- window around today (re-read at each sync). The description is never stored.
CREATE TABLE cal_events(
  id INTEGER PRIMARY KEY,
  account TEXT NOT NULL,
  calendar TEXT NOT NULL,               -- name as configured
  cal_id TEXT NOT NULL,                 -- Google calendar id
  event_id TEXT NOT NULL,               -- Google id (instance id for a recurring event)
  series_id TEXT,                       -- recurringEventId
  title TEXT NOT NULL,
  location TEXT,
  start TEXT NOT NULL,
  end TEXT NOT NULL,
  all_day INTEGER NOT NULL DEFAULT 0,
  busy INTEGER NOT NULL DEFAULT 1,      -- 0: marked "free" in Google
  kind TEXT NOT NULL,
  updated TEXT,
  seen_at TEXT NOT NULL,
  UNIQUE(account, cal_id, event_id)
);
CREATE INDEX cal_events_start ON cal_events(start);
-- What changed in those calendars between two syncs (shown in briefings).
CREATE TABLE cal_changes(
  id INTEGER PRIMARY KEY,
  account TEXT NOT NULL,
  calendar TEXT NOT NULL,
  event_id TEXT NOT NULL,
  change TEXT NOT NULL CHECK(change IN ('new','moved','renamed','cancelled')),
  title TEXT NOT NULL,
  old_start TEXT,
  new_start TEXT,
  seen_at TEXT NOT NULL
);
CREATE INDEX cal_changes_seen ON cal_changes(seen_at);
"#,
    r#"
-- Calendar changes waiting for the user (from mail, from a request, from the
-- planner). Nothing is written in Google before the user accepts.
CREATE TABLE cal_proposals(
  id INTEGER PRIMARY KEY,
  origin TEXT NOT NULL,                 -- mail | user | plan
  message_id INTEGER REFERENCES messages(id) ON DELETE SET NULL,
  op TEXT NOT NULL CHECK(op IN ('create','move','cancel')),
  title TEXT NOT NULL,
  kind TEXT,
  start TEXT,                           -- new times (create, move)
  end TEXT,
  location TEXT,
  old_start TEXT,                       -- the event to change, as the source said it
  account TEXT,                         -- target calendar (configured name)
  calendar TEXT,
  cal_id TEXT,
  event_id TEXT,                        -- target event (move, cancel)
  note TEXT,                            -- why it cannot be applied as is
  status TEXT NOT NULL DEFAULT 'pending' CHECK(status IN ('pending','applied','rejected')),
  action_id INTEGER,
  created_at TEXT NOT NULL,
  decided_at TEXT
);
CREATE INDEX cal_proposals_status ON cal_proposals(status);
"#,
    r#"
-- Blocks of the routines ([[routines]]: sport, languages…), placed by the
-- planner before tasks and pushed to the Second Brain calendar.
CREATE TABLE routine_blocks(
  id INTEGER PRIMARY KEY,
  routine TEXT NOT NULL,
  start TEXT NOT NULL,
  end TEXT NOT NULL,
  status TEXT NOT NULL CHECK(status IN ('planned','done','missed','cancelled')),
  gcal_id TEXT,
  created_at TEXT NOT NULL
);
CREATE INDEX routine_blocks_start ON routine_blocks(start);
"#,
    r#"
-- Work sessions and routine blocks written in one of your own calendars
-- ([[calendars]] with edit = true) instead of the Second Brain calendar.
ALTER TABLE sessions ADD COLUMN ext_account TEXT;
ALTER TABLE sessions ADD COLUMN ext_cal_id TEXT;
ALTER TABLE sessions ADD COLUMN ext_event_id TEXT;
ALTER TABLE routine_blocks ADD COLUMN ext_account TEXT;
ALTER TABLE routine_blocks ADD COLUMN ext_cal_id TEXT;
ALTER TABLE routine_blocks ADD COLUMN ext_event_id TEXT;
"#,
    r#"
-- Themes declared in vault/contexte/themes.md (the model never creates one).
CREATE TABLE theme_meta(
  entity_id INTEGER PRIMARY KEY,           -- entities.id (no FK: merges and resets stay free)
  sensitive INTEGER NOT NULL DEFAULT 0,  -- one node, minimal summary
  declared INTEGER NOT NULL DEFAULT 1
);
-- Themes the model suggested; created only when the user accepts one.
CREATE TABLE theme_proposals(
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  norm TEXT NOT NULL UNIQUE,
  parent TEXT,
  seen INTEGER NOT NULL DEFAULT 1,
  created_at TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'open' CHECK(status IN ('open','accepted','rejected'))
);
-- What Second Brain last wrote in a note's `theme:` / `liens:` header, to tell your edits apart.
CREATE TABLE note_fm(
  entity_id INTEGER PRIMARY KEY,           -- entities.id (no FK: merges and resets stay free)
  theme TEXT,
  liens TEXT
);
"#,
    r#"
-- Reply drafts written during the mail pass and created in Gmail (never sent by the app).
-- The text is kept only until the draft exists in Gmail.
CREATE TABLE mail_drafts(
  id INTEGER PRIMARY KEY,
  message_id INTEGER NOT NULL UNIQUE REFERENCES messages(id) ON DELETE CASCADE,
  account TEXT NOT NULL,
  body TEXT,
  status TEXT NOT NULL DEFAULT 'pending' CHECK(status IN ('pending','created','failed')),
  ext_draft_id TEXT,
  error TEXT,
  created_at TEXT NOT NULL,
  pushed_at TEXT
);
"#,
    r#"
-- People of your network (LinkedIn connections), read from your own data.
-- last_in / last_out: last message received from / sent to them.
CREATE TABLE contacts(
  id INTEGER PRIMARY KEY,
  account TEXT NOT NULL,
  url TEXT NOT NULL,
  name TEXT NOT NULL,
  company TEXT NOT NULL DEFAULT '',
  position TEXT NOT NULL DEFAULT '',
  email TEXT,
  connected_on TEXT,
  last_in TEXT,
  last_out TEXT,
  updated_at TEXT NOT NULL,
  UNIQUE(account, url)
);
-- LinkedIn conversations: metadata only, the messages are read again when needed.
CREATE TABLE linkedin_threads(
  id INTEGER PRIMARY KEY,
  account TEXT NOT NULL,
  conversation TEXT NOT NULL,
  peer_url TEXT NOT NULL DEFAULT '',
  peer_name TEXT NOT NULL DEFAULT '',
  folder TEXT NOT NULL DEFAULT '',
  messages INTEGER NOT NULL DEFAULT 0,
  last_at TEXT NOT NULL,
  last_from_me INTEGER NOT NULL DEFAULT 0,
  updated_at TEXT NOT NULL,
  UNIQUE(account, conversation)
);
-- Reply drafts to LinkedIn messages. LinkedIn has no draft API: the text stays here
-- until you copy and send it yourself (done) or drop it (dismissed); then it is erased.
CREATE TABLE linkedin_drafts(
  id INTEGER PRIMARY KEY,
  thread_id INTEGER NOT NULL REFERENCES linkedin_threads(id) ON DELETE CASCADE,
  for_at TEXT NOT NULL,
  body TEXT,
  status TEXT NOT NULL DEFAULT 'pending' CHECK(status IN ('pending','ready','done','dismissed','failed')),
  error TEXT,
  created_at TEXT NOT NULL,
  written_at TEXT,
  UNIQUE(thread_id, for_at)
);
"#,
    r#"
-- Follow-ups: a message to keep in touch with a contact, chosen by rules
-- (reason: event, silence, anniversary). Text kept until you send or drop it.
CREATE TABLE linkedin_followups(
  id INTEGER PRIMARY KEY,
  contact_id INTEGER NOT NULL REFERENCES contacts(id) ON DELETE CASCADE,
  reason TEXT NOT NULL CHECK(reason IN ('event','silence','anniversary')),
  detail TEXT NOT NULL DEFAULT '',
  body TEXT,
  status TEXT NOT NULL DEFAULT 'pending' CHECK(status IN ('pending','ready','done','dismissed','failed')),
  error TEXT,
  created_at TEXT NOT NULL,
  written_at TEXT,
  closed_at TEXT
);
CREATE INDEX linkedin_followups_contact ON linkedin_followups(contact_id, created_at);
"#,
    r#"
-- Messages written for the user by the routines and `sb draft` (never sent by the app).
-- Mail: created as Gmail drafts once gmail.compose is granted (the text is then erased);
-- other channels: text to copy. `source` is written once.
CREATE TABLE compose_drafts(
  id INTEGER PRIMARY KEY,
  source TEXT NOT NULL UNIQUE,
  channel TEXT NOT NULL,
  recipient TEXT,
  subject TEXT,
  body TEXT,
  account TEXT,
  status TEXT NOT NULL CHECK(status IN ('created','waiting','shown','failed','skipped')),
  ext_draft_id TEXT,
  error TEXT,
  routine TEXT,
  created_at TEXT NOT NULL,
  pushed_at TEXT
);
"#,
    r#"
-- Items of the types declared in config.toml ([[types]]): an entity of kind 'item'
-- plus its type and validated fields, with a memory of kind 'item' for provenance.
CREATE TABLE entities_new(
  id INTEGER PRIMARY KEY,
  kind TEXT NOT NULL CHECK(kind IN ('concept','project','goal','idea','area','theme','item')),
  name TEXT NOT NULL,
  norm TEXT NOT NULL UNIQUE,
  summary TEXT,
  status TEXT NOT NULL DEFAULT 'active' CHECK(status IN ('active','archived')),
  dirty INTEGER NOT NULL DEFAULT 1,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
INSERT INTO entities_new SELECT * FROM entities;
DROP TABLE entities;
ALTER TABLE entities_new RENAME TO entities;

CREATE TABLE memories_new(
  id INTEGER PRIMARY KEY,
  kind TEXT NOT NULL CHECK(kind IN ('profile','episodic','knowledge','decision','idea','goal','resource','item')),
  key TEXT,
  content TEXT NOT NULL,
  norm_hash TEXT NOT NULL,
  epistemic TEXT NOT NULL DEFAULT 'fact' CHECK(epistemic IN ('fact','experience','opinion','hypothesis')),
  occurred_on TEXT,
  recorded_at TEXT NOT NULL,
  block_id INTEGER REFERENCES blocks(id),
  origin TEXT NOT NULL CHECK(origin IN ('deterministic','heuristic','llm','user')),
  status TEXT NOT NULL DEFAULT 'active' CHECK(status IN ('active','superseded','retracted')),
  superseded_by INTEGER REFERENCES memories(id)
);
INSERT INTO memories_new SELECT * FROM memories;
DROP TABLE memories;
ALTER TABLE memories_new RENAME TO memories;
CREATE INDEX memories_kind ON memories(kind, status);
CREATE INDEX memories_key ON memories(key) WHERE key IS NOT NULL;

CREATE TABLE items(
  entity_id INTEGER PRIMARY KEY REFERENCES entities(id),
  type TEXT NOT NULL,                   -- a [[types]] name
  props TEXT NOT NULL DEFAULT '{}',     -- validated fields, JSON object
  updated_at TEXT NOT NULL
);
CREATE INDEX items_type ON items(type);
"#,
    r#"
-- What the model extracted from each block, as validated JSON items ("b" = 1).
-- Lets the memory be rebuilt, exported or re-derived without calling the model again.
CREATE TABLE block_extractions(
  block_id INTEGER PRIMARY KEY REFERENCES blocks(id) ON DELETE CASCADE,
  items TEXT NOT NULL,                  -- JSON array
  model TEXT NOT NULL,                  -- provider/model that produced it
  created_at TEXT NOT NULL
);
"#,
];

pub fn open(path: &Path) -> Result<Connection> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let conn = Connection::open(path)?;
    conn.busy_timeout(std::time::Duration::from_secs(10))?;
    conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL;")?;
    migrate(&conn)?;
    Ok(conn)
}

pub fn open_memory() -> Result<Connection> {
    let conn = Connection::open_in_memory()?;
    conn.execute_batch("PRAGMA foreign_keys=ON;")?;
    migrate(&conn)?;
    Ok(conn)
}

fn migrate(conn: &Connection) -> Result<()> {
    let version: usize = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version >= MIGRATIONS.len() {
        return Ok(());
    }
    // Table rebuilds need FK enforcement off (it can't change inside a transaction).
    let fk: i64 = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0))?;
    conn.execute_batch("PRAGMA foreign_keys=OFF")?;
    let res = (|| -> Result<()> {
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version) {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(sql)?;
            tx.execute_batch(&format!("PRAGMA user_version = {}", i + 1))?;
            let broken: i64 = tx.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| r.get(0))?;
            anyhow::ensure!(broken == 0, "migration {} would break {broken} foreign key(s)", i + 1);
            tx.commit()?;
        }
        Ok(())
    })();
    if fk == 1 {
        conn.execute_batch("PRAGMA foreign_keys=ON")?;
    }
    res
}

/// FTS documents get a rowid derived from (kind, id) so updates are O(1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocKind {
    Memory = 1,
    Block = 2,
    Entity = 3,
    Task = 4,
}

impl DocKind {
    pub fn name(self) -> &'static str {
        match self {
            DocKind::Memory => "memory",
            DocKind::Block => "journal",
            DocKind::Entity => "note",
            DocKind::Task => "task",
        }
    }
    pub fn from_rowid(rowid: i64) -> (DocKind, i64) {
        let k = match rowid % 8 {
            1 => DocKind::Memory,
            2 => DocKind::Block,
            3 => DocKind::Entity,
            _ => DocKind::Task,
        };
        (k, rowid / 8)
    }
}

pub fn fts_upsert(conn: &Connection, kind: DocKind, id: i64, title: &str, body: &str) -> Result<()> {
    let rowid = id * 8 + kind as i64;
    conn.execute("DELETE FROM fts WHERE rowid = ?1", [rowid])?;
    conn.execute(
        "INSERT INTO fts(rowid, title, body, kind) VALUES (?1, ?2, ?3, ?4)",
        params![rowid, title, body, kind.name()],
    )?;
    Ok(())
}

pub fn fts_delete(conn: &Connection, kind: DocKind, id: i64) -> Result<()> {
    conn.execute("DELETE FROM fts WHERE rowid = ?1", [id * 8 + kind as i64])?;
    Ok(())
}

pub fn kv_get(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn.query_row("SELECT value FROM kv WHERE key = ?1", [key], |r| r.get(0)).optional()?)
}

pub fn kv_set(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO kv(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_migration_keeps_entities_and_memories() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
        // Everything before the items migration, then some data, then the rest.
        let before = MIGRATIONS.iter().position(|m| m.contains("CREATE TABLE items(")).unwrap();
        for sql in &MIGRATIONS[..before] {
            c.execute_batch(sql).unwrap();
        }
        c.execute_batch(&format!("PRAGMA user_version = {before}")).unwrap();
        c.execute_batch(
            "INSERT INTO entities(id,kind,name,norm,created_at,updated_at) VALUES (1,'theme','Cooking','cooking','t','t');
             INSERT INTO memories(id,kind,content,norm_hash,recorded_at,origin) VALUES (1,'resource','x','h','t','llm');
             INSERT INTO memory_entities VALUES (1,1);",
        )
        .unwrap();
        migrate(&c).unwrap();
        let kept: i64 = c
            .query_row("SELECT count(*) FROM memory_entities me JOIN entities e ON e.id=me.entity_id", [], |r| r.get(0))
            .unwrap();
        assert_eq!(kept, 1);
        c.execute_batch(
            "INSERT INTO entities(id,kind,name,norm,created_at,updated_at) VALUES (2,'item','Carbonara','carbonara','t','t');
             INSERT INTO items VALUES (2,'recipe','{}','t');
             INSERT INTO memories(kind,content,norm_hash,recorded_at,origin) VALUES ('item','Carbonara','h2','t','llm');",
        )
        .unwrap();
    }

    #[test]
    fn migrations_are_idempotent() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x.db");
        drop(open(&p).unwrap());
        let c = open(&p).unwrap();
        let v: usize = c.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, MIGRATIONS.len());
    }

    #[test]
    fn migration_2_keeps_data_and_references() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("v1.db");
        {
            let c = Connection::open(&p).unwrap();
            c.execute_batch(MIGRATIONS[0]).unwrap();
            c.execute_batch(
                "PRAGMA user_version=1;
              INSERT INTO entities(kind,name,norm,created_at,updated_at) VALUES('concept','X','x','t','t');
              INSERT INTO memories(kind,content,norm_hash,recorded_at,origin) VALUES('knowledge','c','h','t','llm');
              INSERT INTO memory_entities VALUES(1,1);",
            )
            .unwrap();
        }
        let c = open(&p).unwrap();
        let n: i64 = c.query_row("SELECT count(*) FROM memory_entities me JOIN memories m ON m.id=me.memory_id JOIN entities e ON e.id=me.entity_id", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
        c.execute("INSERT INTO entities(kind,name,norm,created_at,updated_at) VALUES('area','AI','ai','t','t')", [])
            .unwrap();
        c.execute("INSERT INTO memories(kind,content,norm_hash,recorded_at,origin) VALUES('resource','crt.sh','h2','t','llm')", []).unwrap();
        assert!(c.execute("INSERT INTO memory_entities VALUES(99,1)", []).is_err(), "FKs enforced again");
    }

    #[test]
    fn fts_roundtrip() {
        let c = open_memory().unwrap();
        fts_upsert(&c, DocKind::Memory, 5, "PostgreSQL", "indexes and vacuum").unwrap();
        fts_upsert(&c, DocKind::Memory, 5, "PostgreSQL", "replaced body").unwrap();
        let n: i64 = c.query_row("SELECT count(*) FROM fts WHERE fts MATCH 'replaced'", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
        assert_eq!(DocKind::from_rowid(5 * 8 + 1), (DocKind::Memory, 5));
    }
}
