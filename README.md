<div align="center">

# 🧠 Second Brain

**Write your day in plain words. Get tasks, a searchable memory and a planned week.**
_Local-first: Markdown notes and one SQLite file you own, one model call per changed note._

[![CI](https://img.shields.io/github/actions/workflow/status/jonathan-is-working/second-brain/ci.yml?branch=main&style=for-the-badge&logo=githubactions&logoColor=white&label=CI)](https://github.com/jonathan-is-working/second-brain/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/Rust-1.88%2B-dea584?style=for-the-badge&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![SQLite](https://img.shields.io/badge/SQLite-FTS5-003b57?style=for-the-badge&logo=sqlite&logoColor=white)](https://www.sqlite.org/fts5.html)
[![License](https://img.shields.io/badge/License-MIT%20%2F%20Apache--2.0-blue?style=for-the-badge)](#-license)
[![PRs Welcome](https://img.shields.io/badge/PRs-welcome-brightgreen?style=for-the-badge)](CONTRIBUTING.md)

<p align="center">
  <a href="#%EF%B8%8F-preview">Preview</a> •
  <a href="#-features">Features</a> •
  <a href="#-quick-start">Quick Start</a> •
  <a href="#%EF%B8%8F-commands">Commands</a> •
  <a href="#-build-on-it">Build on it</a> •
  <a href="#-contributing">Contributing</a> •
  <a href="#-license">License</a>
</p>

</div>

---

## 🖼️ Preview

<div align="center">

![Today view](docs/web-today.png)

<table>
<tr>
<td><img src="docs/web-command-menu.png" alt="Command menu"></td>
<td><img src="docs/web-board.png" alt="Task board"></td>
</tr>
<tr>
<td align="center"><sub>Web - <code>Ctrl K</code> command menu</sub></td>
<td align="center"><sub>Web - tasks as a board</sub></td>
</tr>
<tr>
<td><img src="docs/web-calendar.png" alt="Calendar"></td>
<td><img src="docs/web-graph.png" alt="Knowledge graph"></td>
</tr>
<tr>
<td align="center"><sub>Web - calendar</sub></td>
<td align="center"><sub>Web - knowledge graph</sub></td>
</tr>
</table>

<details>
<summary>More screenshots</summary>

![Journal editor](docs/web-journal.png)
![Knowledge tree](docs/web-knowledge.png)
![Collections](docs/web-collections.png)
![Terminal dashboard](docs/tui-dashboard.png)
![Terminal themes](docs/tui-themes.png)

</details>

</div>

---

## ✨ Features

- **Just write** - type, dictate or paste a daily note, with no syntax or forms
- **Tasks and deadlines** - "send the report by Monday, it's urgent" becomes a dated, prioritised task
- **Memory you can question** - search or ask, and get answers quoting the dated note they come from
- **A planned week** - work sessions placed around your calendar, optionally synced with Google Calendar
- **Your files, your model** - Markdown plus SQLite; Claude, Codex, the Anthropic API or none

---

## 🚀 Quick Start

**Prerequisites:** Rust 1.88+, and the Claude or Codex CLI (or an Anthropic API key) for reading notes.

```sh
git clone https://github.com/jonathan-is-working/second-brain && cd second-brain
cargo install --path . --locked   # installs `sb`
sb init                           # creates ~/second-brain (or $SB_HOME)
$EDITOR "$(sb journal)"           # write today
sb ingest                         # or keep `sb daemon` running
sb web                            # browser UI (sb dash for the terminal)
```

Try a fictional week first: `scripts/demo.sh /tmp/sb-demo && SB_HOME=/tmp/sb-demo sb web` (add `SB_DEMO_PROVIDER=none` to stay offline).

Settings live in `~/second-brain/config.toml`, every key optional: your areas of interest, the model provider, and your own item types (books, recipes, clients), see [examples/types.toml](examples/types.toml).

---

## ⌨️ Commands

| Command | Description |
| :--- | :--- |
| `sb web` | Browser UI: today, calendar, journal, tasks, knowledge, graph, collections |
| `sb dash` | The same in the terminal, keyboard-driven, 9 themes shared with Neovim |
| `sb journal` | Print the path of today's note, creating it if needed |
| `sb ingest` | Read changed notes now (one model call per changed note) |
| `sb search <words>` | Full-text search over memories, notes, tasks and journals, no model |
| `sb ask "<question>"` | Answer from your notes, citing dated sources |
| `sb tasks` / `sb today` | Tasks by priority, today's agenda |
| `sb plan --apply` | Schedule work sessions for the coming days |
| `sb memory --correct <id> "<text>"` | Correct a memory; the old version stays in its history |
| `sb forget --text "<words>"` | Erase a passage and everything derived from it, then check the bytes on disk |
| `sb export` / `sb import` | Portable JSON Lines; import rebuilds memory with no model call |
| `sb undo` | Undo an action from the activity log |

`sb help` lists everything else (calendar, sync, synth, items, doctor). Editors: the [Neovim plugin](contrib/nvim/README.md), or open `~/second-brain/vault` in Obsidian.

---

## 🧩 Build on it

[`crates/sb-memory`](crates/sb-memory/README.md) is the memory engine alone: Markdown notes in, dated and sourced evidence out, with history, corrections, verifiable erasure and a portable export. Bring any model, or none.

```rust
let mem = sb_memory::Memory::open(home, Some(Box::new(my_extractor)))?;
mem.ingest()?;
let ctx = mem.context("Where do I live?")?;   // give ctx.text to your model
```

Run `cargo run -p sb-memory --example minimal`. Measured on LongMemEval and LoCoMo in [bench/README.md](bench/README.md); how it works in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

Guides: [Google Calendar](docs/GOOGLE_CALENDAR.md) • [Sync with a phone](docs/SYNC.md) • [Home server](docs/SERVER.md) • [Security](SECURITY.md) • [Privacy](PRIVACY.md) • [Changelog](CHANGELOG.md)

---

## 🍴 This fork

This fork keeps the upstream engine and adds an organisation assistant on top of it, in the
application crate (`src/`); the engine only gained the hooks it needs (declared themes,
capture-pad notes, a briefing section supplied by the application) and keeps the note syntax:

| Command | Description |
| :-- | :-- |
| `sb hello` · `sb bye` | Morning routine (the day, important items first) · evening routine (evening pass, then you confirm each change). Both write what you have to say; nothing is sent |
| `sb draft "<situation>"` | One message in your style: a Gmail draft for a mail, text to copy for Slack, Teams, LinkedIn or anything else; never sent |
| `sb mail …` · `sb account …` | Read-only Gmail: summaries and proposed tasks, nothing sent |
| `sb agenda …` | Calendars of several accounts as busy time, changes proposed and confirmed one by one |
| `sb linkedin …` | Your own LinkedIn data (data portability API), read only |
| `sb serve` | The PWA in `web-pwa/` and the API, with the daemon's schedule |

The fork keeps the note syntax that upstream dropped: `- [ ] title 2026-01-08 ~2h !! +project`,
« À faire : », « Idée : » are read by rules at no model cost; free text goes to the model, and
waits for it when there is none. Goals live in `vault/objectifs/*.md`: their milestones use the
same syntax and become dated tasks.
Guides: [Mail](docs/MAIL.md) • [LinkedIn](docs/LINKEDIN.md) • [Calendars](docs/AGENDAS.md) • [Routines](docs/ROUTINES.md) • [PWA](docs/WEB.md)

---

## 🤝 Contributing

Issues and pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md) for local checks and guidelines.

---

## 📜 License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.

<div align="center">
  <sub>The model never edits your journal: every task and memory points back to the line it came from.</sub>
</div>
