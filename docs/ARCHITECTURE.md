# Architecture & internals

Details behind the [README](../README.md): how `sb` understands, stores, plans and stays cheap.

## How notes are understood

**Notes have no syntax.** A note is plain text, typed, dictated or pasted; nothing in it
is a command. Rust splits it into blocks (paragraphs and lists), sends the new ones
to the model, and validates what comes back. Without a model (provider `none`,
`--offline`, or the daemon with `daemon_llm = false`) new blocks wait as `pending`
and nothing is guessed.

**Hierarchical themes (scales to thousands of items).** Everything is organised
as *grand theme › theme › item* (e.g. Health › Running › "Half-marathon plan").
The example grand themes and themes given to the model come from `[taxonomy]` in
`config.toml` (with an optional `about` sentence and extra `rules`), so the tree grows
along your own domains. The taxonomy itself stays small, so it is always in the prompt; item
detail is loaded only where needed: while the whole map fits `knowledge_map_tokens`
one call does everything, beyond that a routing call first picks the grand
themes/themes a note touches, then extraction goes deep into just those. The
reflection agent works one grand theme at a time.

**Syntheses.** Daily (from that day's memories, tasks and new links), weekly (from
the dailies) and monthly (from the weeklies) syntheses are written to
`vault/summaries/{daily,weekly,monthly}/` with `[[links]]` to your notes, in the
configured `language`. The daemon writes them at `synthesis_time` (weekly on
Sundays, monthly on the last day) and catches up missed ones; unchanged periods
cost nothing.

**The model does the understanding.** A changed note is read in one call
(up to `max_batch_tokens`, 12k by default), together with a compact map of everything
the brain already knows grouped by area, so it can group what belongs together and
link new notes to old ones (`link` items, each with a short *why*). After new items
appear, a reflection pass (`sb connect`) looks at the whole graph and adds missing
connections and areas. Rust only validates names, dates and ranges and applies the
result transactionally; every link is undoable. Measured on a dense 200-line clipped
note: 1 extraction call (6.6k in / 10k out) + 1 connect call (1.7k / 1.8k), about
$0.008 API-equivalent.

Lists are understood as a whole: numbered items (`1.`, `1)`, `1.Text`, `1️⃣`, even
separated by blank lines), adjacent bullets, and an intro line ending with `:` form
one block, so "7 date ideas" becomes one idea, not seven fragments. Pasted
content works too: articles/posts are stored as opinions or claims (not facts),
short lines and links (a tool's URL, a paper title) become **to-explore resources**, and
everything is attached to broad **area hubs** (Work, Learning, Health,
Finance…) that act as the backbone of the graph.

A note such as *"The quarterly report is due next Thursday, it's urgent. I'm more
productive in the morning. This could be useful for my SaaS project."* becomes a
deadline, a profile fact and a project link. Relative dates are resolved by
`dates.rs` (English and French) and given to the model as hints, so "next Thursday"
is always the right day.

## Architecture

One controller (`Brain`) with deterministic Rust components; the model is a
function that turns text into validated JSON. No agent loop, no tools for the model.

The repository is a Cargo workspace. `crates/sb-core` is the engine (no UI, no
third-party service); the `sb` binary at the root adds the interfaces and integrations.

```
crates/sb-core/src/          the engine, usable as a library
  brain.rs        controller handle: config + SQLite + provider + clock
  journal.rs      line-based Markdown block parser (paragraphs, lists)
  dates.rs        relative date resolution (also fed to the model as hints)
  ingest.rs       change detection (file hash → block hashes), batching, extraction prompt
  inference.rs    providers (Claude CLI, Codex CLI, Anthropic API, mock), budget, cache, retries, timeouts
  memory.rs       typed items, validation, dedupe, task matching, supersession, provenance
  notes.rs        Obsidian notes generated from SQLite (user text outside markers preserved)
  retrieval.rs    L0 SQL answers, L1 FTS5/BM25, L3 bounded context pack
  tasks.rs        operational memory, priority score, task commands
  planner.rs      deterministic scheduler + incremental replanning diff
  briefing.rs     daily briefing, proactive alerts (shown once per state)
  consolidate.rs  deferred maintenance, VACUUM INTO backups
  connect.rs      reflection pass: links new items to the graph, taxonomy routing
  types.rs        declared item types ([[types]]): schema checks, field validation
  synth.rs        daily / weekly / monthly syntheses (+ synth_page.rs, synth.html)
  graph.rs        self-contained HTML knowledge graph (graph.html template, no network)
  actions.rs      audit log + undo
  db.rs           schema/migrations (PRAGMA user_version), FTS helpers
  ui.rs           terminal spinner/progress (TTY only)

src/                         the `sb` application
  main.rs         CLI
  server.rs       HTTP API (job queue) for remote clients and the local web UI
  api_reads.rs    read models shared by both clients (+ api_workspace.rs)
  calendar.rs     Google OAuth (PKCE loopback), free/busy, dedicated calendar sync
  gtasks.rs       two-way Google Tasks sync (signatures, tombstones)
  gcal_admin.rs   events of your own calendar: list, delete/restore, periods, plain-text events
  sync.rs         journal sync with the phone through git (three-way merge)
  dash.rs         terminal dashboard (ratatui), English/French
  theme.rs        interface themes shared with nvim (data/theme.json)
  daemon.rs       event loop: notify watcher (+ polling fallback), persisted timers

web/                         the browser UI: index.html, css/ and one js/ file per view, compiled into `sb`
```

### Fork: application modules

The fork's additions live in the application crate and call the engine like any other client:

| Module | Role |
| :-- | :-- |
| `src/mail/` | Gmail read only (incremental, `historyId`), sorting, watched senders, reply drafts (never sent), Slack read only |
| `src/agendas/` | Calendars of several accounts: busy time, changes, proposals confirmed one by one, writes logged and undoable |
| `src/daily.rs`, `src/evening.rs`, `src/compose.rs` | `sb hello`, `sb bye`, the evening recap and the messages to write |
| `src/objectives.rs` | Goals of `vault/objectifs/`: milestones written with the task syntax become dated tasks by rules |
| `src/pad.rs` | The capture pad: new text becomes a journal note framed `<note>` for the model |
| `src/linkedin/` | Your own LinkedIn data (data portability API), reply drafts and follow-ups to copy |
| `src/ingest.rs`, `src/briefing.rs` | The engine's ingestion and briefing, plus goals and the mail section |
| `web-pwa/` | The PWA served by `sb serve`; `web/` is the upstream interface of `sb web` |

The engine gained only generic hooks: `taxonomy` (themes declared in the vault), capture-note
framing in `ingest`, `briefing::generate_with`, and the fork's migrations, which run before
upstream's so existing databases keep their version numbers.

**Note syntax (fork).** Upstream reads every block with the model. The fork reverts that change:
checkboxes, dates, `~` estimates, `!` priorities, `+` projects and the `Todo:`/`À faire :`,
`Decision:`/`Décision :`, `Idea:`/`Idée :`, `TIL:`/`Appris :` prefixes are read by rules in
`journal::explicit` (no model call, status `deterministic`); other blocks go to the model in
batches. Without a model they stay pending (no heuristic guess), so `sb import` can replay an
exported extraction into them. Rule-read items are rebuilt from the journal itself, so they
need no export.

### Memory model

| Category | Storage | Notes |
|---|---|---|
| Profile | `memories(kind='profile', key)` | same key → old fact `superseded_by` new; shown in `summaries/Profile.md` |
| Episodic | `memories(kind='episodic', occurred_on, recorded_at)` | when it happened ≠ when written |
| Knowledge | `memories(kind='knowledge')` + concept `entities` + `links` | Markdown notes in `knowledge/`, `epistemic` = fact / opinion / hypothesis |
| Decisions, ideas, goals | `memories` + entities | ideas are stored as hypotheses |
| Operational | `tasks`, `sessions`, `busy` | status is authoritative; proposed (“maybe”) ≠ open; planned ≠ done |
| Declared items | entity `kind='item'` + `items(type, props)` + `memories(kind='item')` | types and fields come from `[[types]]`; notes in `items/<Plural>/` |

### Declared item types

`[[types]]` in `config.toml` (parsed and checked by `types.rs`) adds item types without
code. The extraction prompt lists each type with its description and typed fields, and
the model answers with `{"t":"item","type":"book","title":…,"fields":{…}}`. Rust then:

- rejects unknown types and invalid values (number out of range, choice not listed,
  bad date or url), normalises the rest (lists split, numbers parsed, dates resolved);
- reuses the entity with the same name, merges fields (new values win, a vaguer string
  contained in the stored one does not), stores them as JSON in `items.props`;
- places the item in the theme tree, links it to a project, and writes a memory
  ("Dune (book): author: Frank Herbert") for provenance and full-text search;
- logs `item_recorded` with an undo that restores the previous fields or archives a
  new item.

The graph shows items
by their type, `sb items` and `GET /v1/types` / `GET /v1/items` list them, and the web
UI's Collections page shows one sortable table per type.

Every memory and task keeps `block_id` → `blocks` → `sources` (file + line):
`sb search` shows `journal/2026-11-07.md:3`, notes link `[[2026-11-07]]`.

### Ingestion guarantees

- Unchanged file (hash) → zero work. Changed file → only new blocks are processed.
- Same content twice → no duplicates (block hash per source, memory `norm_hash`,
  near-duplicate check per entity, task title matching).
- Changing a task's date in a note updates the existing task; done/cancelled tasks are
  never reactivated by old text (`ignored: … already done` is reported).
- Removing text never deletes memories (the block is marked `present=0`, kept for provenance).
- Each batch is applied in one SQLite transaction; malformed output, timeouts and
  provider outages leave blocks `pending` (bounded attempts, then `failed`).
- Original journals are never written. Generated notes are atomic writes; entities stay
  `dirty` until written, so a crash between DB commit and file write self-heals.

### Scheduling

`planner::schedule` is a pure function: free time = work hours − protected time −
busy events (padded by breaks) − kept sessions; tasks in earliest-deadline order,
then priority score; blocks between `min_block` and `max_block`, daily focus cap,
max blocks per task per day, no tiny tail fragments. Replanning keeps valid future
sessions and only cancels/re-places invalid ones (task done, conflicts, after a
moved deadline, surplus) and missing minutes. Unestimated tasks use the default
estimate and are flagged in the plan and briefing. Calendar writes are limited to
the dedicated calendar by OAuth scope, honour `dry-run`/`auto`, and are undoable.

## Model providers

| `provider.kind` | How | Measured overhead |
|---|---|---|
| `claude` (default) | `claude -p --output-format json --tools "" --system-prompt … --no-session-persistence --setting-sources "" --strict-mcp-config` | ~1.0-1.5k input tokens per call |
| `codex` | `codex exec --ephemeral --sandbox read-only --json -` | **~17.5k** input tokens per call (agent harness prompt) |
| `anthropic-api` | Messages API with `ANTHROPIC_API_KEY` | prompt only (not live-tested here) |
| `none` | notes wait until a model is configured | 0 |

The CLI adapters use your existing CLI login; `sb` does not assume API access.
Check that unattended use of your plan is allowed by your provider's terms; the
daily budget (`[budget] max_calls_per_day`, `max_input_tokens_per_day`) caps usage,
and when it is exhausted work is queued, never dropped, and everything that needs
no model (tasks, plan, search, UIs) keeps working. Subprocesses run without a shell, with a timeout, exit-code
checks and at most `max_retries` retries; the model gets no tools.

## Token efficiency (measured, 2026-11-07, Claude CLI `haiku`)

| Workflow | Calls | Input tokens | Notes |
|---|---|---|---|
| Example journal, 7 blocks | 1 | 1,549 | API-equivalent $0.0011 |
| Re-ingest unchanged journal | 0 | 0 | file hash short-circuit |
| Append 2 sentences | 1 | ~1.5k | only the new block is sent |
| `sb ask` free-form question | 1 | 1,089 | prompt ~245 tokens: profile + top tasks + top memories |
| `sb ask "what are my deadlines?"`, `tasks`, `today`, `plan`, `briefing`, `search` | 0 | 0 | |
| Same `ask` repeated | 0 | 0 | prompt-hash cache |
| Same 1-block journal via Codex CLI | 1 | 17,958 | why Claude is the default |

The CLI reports more output tokens (~1.2-1.6k) than the visible JSON (~200
tokens); that overhead is on the provider side. `sb stats` shows per-purpose calls,
tokens (flagged when estimated), average prompt size, cache hits and
API-equivalent cost (an estimate from the CLI, not a subscription charge).

## Privacy & safety

- Only the new journal blocks plus a few known names/IDs relevant to them are sent
  to the model - never the vault. Retrieval for `ask` is capped by token budgets.
- Journal text is wrapped as data (`<journal>…</journal>`, closing tag neutralized);
  the model has no tools; its output can only produce whitelisted item types that are
  validated (types, ranges, dates, block indices) before a transaction applies them.
  Unknown "actions" are rejected and reported.
- Calendar writes go to a dedicated "Second Brain" calendar and are dry-run by
  default (`autonomy.calendar_writes`). Reading/editing your own calendars
  (`calendar.events` scope) is opt-in with `sb calendar auth --events`; deletions
  list first, need `--yes`, and are restorable.
- Secrets: Google token in `data/secrets/` (0600), client secret via env; API key via env.
  Nothing secret is logged.
- Audit log (`sb log`) for every automated change; `sb undo` for tasks, memories,
  supersessions and session plans.
- Backups: `sb consolidate` (run nightly by the daemon) writes a consistent
  `data/backups/brain-YYYY-MM-DD.db` via `VACUUM INTO` and keeps 7. Back up the vault
  with git/Syncthing; `data/secrets` is git-ignored.

## Running in the background

```sh
cp examples/second-brain.service ~/.config/systemd/user/
systemctl --user daemon-reload && systemctl --user enable --now second-brain
journalctl --user -u second-brain -f
```

The daemon refuses to start twice (SQLite heartbeat lease), catches up on changes
made while it was stopped, and stops cleanly on SIGINT/SIGTERM. Daily jobs
(briefing at `briefing_time`, maintenance at `maintenance_time`) are tracked in
SQLite so restarts don't repeat or skip them. Alerts go to the log and, optionally,
`notify_command` (e.g. `["notify-send", "Second Brain"]`), each shown once per state.

With `daemon_llm = false` under `[autonomy]`, the daemon makes no model call at
all: it still syncs the journal with the phone, Google Calendar and Tasks and
writes the briefing without its model note. New text stays pending, and syntheses
wait, until a manual `sb ingest` (or `sb sync`, which ingests what it pulled).

## Tests

```sh
cargo test --workspace                                # no network, no paid inference
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

Integration tests (`tests/pipeline.rs`) use a mock provider and a fake calendar:
end-to-end extraction of the example journal, idempotent/incremental re-ingestion,
task edits and done-authority, history on deletion, profile supersession + undo,
malformed JSON / timeouts / outages / budget exhaustion, notes waiting without a model,
zero-call deterministic queries and bounded `ask` context, prompt injection,
scheduler invariants (no overlaps, busy time, deadlines, workload, protected time),
incremental replanning on calendar changes, calendar outage, briefing/alert
de-duplication, note recovery after interruption, and the Claude CLI subprocess
adapter through a fake executable. CI runs the same checks on Linux and macOS.

## Known limitations

- Google needs your own OAuth client ([setup](GOOGLE_CALENDAR.md)). While its
  consent screen is in *Testing*, Google expires the login after 7 days.
- With the minimal `freebusy` scope the agenda shows external events as "busy" without titles.
- `anthropic-api` provider is implemented but was not live-tested (no API key).
- Date hints and quick-add dates understand common English and French phrases only.
- Entity matching is lexical (normalized names, "X project" → "X"); no aliases or
  renames yet. Semantic (embedding) search is deliberately not implemented: FTS5 is
  the baseline until retrieval evaluation shows a need.
- Task status changed via the CLI lives in SQLite only; the database is not fully
  rebuildable from the vault (use the daily backups).
- Editing inside a generated `sb:begin/sb:end` block is overwritten; write outside it.
- Missed sessions are inferred (past + not marked done); mark real progress with
  `sb session <id> done`.
- Tested on Linux only. macOS builds in CI; the daemon has no launchd example yet
  and live nvim theme switching only reaches the nvim hosting `sb dash` there.
  Windows is not supported.
- No prebuilt binaries yet, and the `second-brain` name is taken on crates.io:
  install from source.
