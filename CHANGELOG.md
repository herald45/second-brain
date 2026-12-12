# Changelog

All notable changes are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/) (0.x: breaking changes can happen in
minor versions).

## [Unreleased]

### Added in this fork

Mail (read only), drafts, routines, agendas, goals, LinkedIn and the PWA, kept on top
of the upstream engine.

- The note syntax stays: the fork reverts upstream's "drop the heuristic extractor and
  note syntax". Checkboxes, dates, estimates, priorities, projects and the English and
  French prefixes are read by rules; free text goes to the model and waits for it
  offline (no heuristic guess, so `sb import` can replay it).
- The PWA moved to `web-pwa/`; `web/` is the upstream interface opened by `sb web`.
- Message drafts in `sb hello`, `sb bye` and the new `sb draft "<situation>"`: rules
  find what asks for a message (tasks and events with envoyer, répondre, relancer,
  écrire, mail, message, remercier; mails to answer; a meeting noted in today's
  journal), then **one** `drafts` call writes at most 5 in the style of
  `vault/contexte/style-ecriture.md`, the rest listed « à rédiger ». A mail becomes a
  Gmail draft (in its thread, or a new one) once `gmail.compose` is granted; Slack,
  Teams, LinkedIn and others are text to copy. Nothing is sent. Table `compose_drafts`.
- A watched sender with `summary_mode = "model"` may get reply drafts.
- `schedule.sessions_all_day`: work sessions written as all-day events (free), the
  planned time at the start of the title; moving one to another day keeps its time.
- Web: *Messages à envoyer* in Aujourd'hui and Ce soir (texts of the routines to copy,
  then « Envoyé » or « Écarter »); route `POST /v1/messages/<id>/<sent|dismiss>`.
- `sb agenda push`: writes the sessions and routine blocks already planned, without
  planning again.
- `mail.draft_accounts`: project of a task -> account holding its mail drafts. With
  several draft accounts and no entry, the draft waits instead of guessing.
- Web app redone: *Aujourd'hui* (the day as `sb hello` shows it, mail as counts),
  *Ce soir* (`sb bye`'s questions answered one at a time), *Objectifs* (milestones
  and their tasks), *Bloc-notes* with **Ranger et pousser** (sorts now, pushes the
  vault), *Mémoire* as a network. Routes `/v1/today`, `/v1/evening`,
  `/v1/objectives`; jobs `evening_plan`, `pad_push`. See [docs/WEB.md](docs/WEB.md).
- `scripts/sb-serve.sh` and `scripts/macos-autostart.sh`: `sb serve` started at
  login on macOS (LaunchAgent).
- Slack accounts (`kind = "slack"`, read only): messages of your conversations
  go through the mail pipeline, so dated events found in Slack become calendar
  proposals at the next ingestion. See [docs/MAIL.md](docs/MAIL.md#slack-read-only).
- Goals: `vault/objectifs/*.md` (due date in the header, milestones as checkboxes)
  become dated tasks the planner places, by rules only.
- `provider.model_write`: a second model for writing (morning note, evening
  synthesis, reply drafts, syntheses); sorting and extraction keep `provider.model`.
- `sb hello` (morning: the day, important items first with rule-based notes, at most
  one model call, nothing written outside) and `sb bye` (evening pass, then every
  calendar change, proposal and suggestion confirmed one by one; nothing sent).
- Reply drafts (opt-in `"drafts"` service, `gmail.compose`): marked by the mail
  sorting, written in one batched call, created in Gmail in the thread, never sent. See
  [docs/MAIL.md](docs/MAIL.md#reply-drafts-optional).

### Added

- Portable memory: what the model extracts from each journal block is stored
  (`block_extractions`). `sb export` writes it as JSON Lines, and `sb import`
  rebuilds the memory of a fresh brain from that file and the journals with no
  model call. `sb reprocess` forgets the stored extraction and asks the model
  again. Memories extracted before this version are not in the export until
  their journal is reprocessed.
- `sb-bench`: an offline, reproducible retrieval benchmark (LongMemEval,
  LoCoMo, a French/English suite) comparing the engine with simpler baselines.
  `--answers` also grades final answers with a model against reference answers
  (no memory, the engine, the annotated evidence), with cached calls.
- `sb memory --correct <id> "text"`: correct a memory; the old version stays in
  its history and the correction can be undone.
- Export format v2: corrections, retractions and task states travel with the
  extractions, keyed by journal path and text hash. Version 1 files still import.
- `sb forget (--text | --block path:line | --memory id) [--yes] [--backups]`:
  erase journal paragraphs and everything derived from them (memories, tasks,
  links, index, cached answers, log entries, syntheses, generated note regions),
  compact the database, then check its bytes and the vault for the text. Without
  `--yes` it only shows the plan. Backups that still hold the text are listed, and
  deleted with `--backups`; git history is reported, not rewritten.
- `sb-memory` crate: the memory engine's stable API (`ingest`, `search`,
  `context`, `history`, `correct`, `retract`, `forget`, `export`, `import`) with a
  pluggable extractor, a runnable example and no network stack.

- `sb web`: a local web UI (today with deadlines, to-do and calendar,
  journal editor with save & analyze, tasks as a list or a drag-and-drop board
  by day / week / month, knowledge tree, interactive graph, collections, activity),
  light and dark, keyboard-first (`Ctrl K` command menu, `c` new task, `e` new
  event, `p` plan the week, `g` + letter to switch views, `?` for shortcuts, undo
  from toasts and `Ctrl Z`). Deadlines are set in one click or by dropping a task
  on a calendar day; events are added, edited and removed from the day's schedule (kept
  locally when Google is not connected). A Calendar page shows a day,
  a week or a month (06:00-23:00 by default, range kept per browser): drag events and
  work sessions to another time or day, resize them, drag on a free slot to create an
  event, drop a task on a day to set its deadline.
  The journal saves itself as you type and offers three text layouts.
- `sb-core` library crate: the engine without UI or integrations, with a
  runnable example and `Provider::custom` to plug any model.
- `[taxonomy]` configuration: your own example domains, a description of the
  writer and extra extraction rules.
- `scripts/demo.sh` and a neutral example week of journals.
- Declared item types: `[[types]]` in config.toml adds books, recipes, clients…
  with typed fields, filled by the model, validated by Rust, stored with provenance and undo, shown as notes in `items/`, in the
  graph, `sb items`, `/v1/types` and `/v1/items`, and the web Collections page.
- Three-way Git synchronization for Markdown journals, with merge review.
- Authenticated Android API for journal analysis, graph, activity, tasks,
  agenda, knowledge, and history. Analysis jobs survive service restarts.
- Optional daemon mode that defers model calls while keeping journal sync active.
- Quick add and date hints understand common French dates ("demain", "avant
  vendredi", "dans 3 jours", "le 20 novembre").

### Changed

- `sb ask` gives the model up to 16,000 tokens of evidence (`[budget]
  memory_tokens`, was 800, and `whole_memory_tokens`, was 4000), no longer cut to
  12 results of 300 characters. On 140 LongMemEval questions, answers went from
  50% to 84% right, the same as with the annotated evidence alone, for about
  $0.005 more per question (API-equivalent, Haiku). The default daily input
  budget rises to 400,000 tokens. Existing config files keep their values.
- The Anthropic API provider is a default `sb-core` feature (`anthropic-api`),
  so the engine can be built without an HTTP client.
- `sb ask` sends the whole journal while it fits in `[budget]
  whole_memory_tokens` (4000 by default) instead of searching, and answers
  "nothing in your notes" with no model call when no evidence is found. On the
  small-memory benchmark suite this finds every piece of evidence, against 59%
  with search alone; large memories are unchanged.

- Costly model passes are off by default until the memory benchmark shows they
  help: the theme tree in extraction (`[taxonomy] enabled`), the connection pass
  after ingestion (`[ingest] auto_connect`), theme routing on large brains
  (`[ingest] route_themes`) and the maintenance summaries and connection pass
  (`[reflection] summaries`, `connect`). Ingestion is one call per batch. Set
  the keys to `true` to get the previous behaviour; `sb connect` still runs on
  demand. An existing `config.toml` without `[taxonomy] enabled = true` stops
  placing new items in themes.

- Notes have no syntax any more: write, dictate or paste plain text and the model
  reads all of it. Checkboxes, `~2h`, `!!`, `+project`, `TIL:` / `Idea:` /
  `Decision:` prefixes, type prefixes and the offline heuristic extractor are
  gone; without a model, new text waits for the next analysis. Quick add keeps a
  title and an optional date. `[ingest] min_block_words` and `[[types]] prefix`
  are ignored if still present.
- The repository is a Cargo workspace (`crates/sb-core` + the `sb` app).
- Extraction prompt examples are neutral instead of student and security themed.
- Text written to Google follows the content language; API messages are English.
- Dashboard task rows align details on the right and end long titles with "…".
- The agenda includes events added to the Second Brain calendar in Google.

## [0.1.0] - 2026-11-09

First public version.

### Added

- Markdown journal ingestion: change detection per block, deterministic syntax
  (checkboxes, dates, estimates, priorities, `+project`), one batched model call
  for the rest, validated JSON, provenance for every item.
- Memory: profile, episodic, knowledge, decisions and ideas, hierarchical themes,
  reflection pass (`sb connect`), `sb unlink`, `sb reprocess`, audit log and undo.
- Tasks and planning: priority score, deterministic scheduler, incremental
  replanning, daily briefing, alerts.
- Google Calendar (dedicated calendar, opt-in access to your own calendars) and
  two-way Google Tasks sync; `sb event` from plain text.
- Daily, weekly and monthly syntheses; offline HTML knowledge graph.
- `sb dash`: terminal dashboard (board, activity, themes, commands, graph),
  English/French, 9 themes shared with nvim.
- Optional nvim plugin (`contrib/nvim`).
- Providers: Claude CLI, Codex CLI, Anthropic API, none.

[Unreleased]: https://github.com/jonathan-is-working/second-brain/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/jonathan-is-working/second-brain/releases/tag/v0.1.0
