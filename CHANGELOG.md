# Changelog

All notable changes are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/) (0.x: breaking changes can happen in
minor versions).

## [Unreleased]

### Added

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
- Three-way Git synchronization for Markdown journals, with merge review.
- Authenticated Android API for journal analysis, graph, activity, tasks,
  agenda, knowledge, and history. Analysis jobs survive service restarts.
- Optional daemon mode that defers model calls while keeping journal sync and
  deterministic extraction active.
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

### Changed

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
