<div align="center">

# 🧠 Second Brain

**Write a daily Markdown journal. Get tasks, notes, a knowledge graph and a planned week.**
_A local-first, token-efficient second brain in Rust, with a vim-like terminal dashboard and nvim integration._

[![CI](https://img.shields.io/github/actions/workflow/status/jonathan-is-working/second-brain/ci.yml?branch=main&style=for-the-badge&logo=githubactions&logoColor=white&label=CI)](https://github.com/jonathan-is-working/second-brain/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/Rust-1.88%2B-dea584?style=for-the-badge&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![License](https://img.shields.io/badge/License-MIT%20%2F%20Apache--2.0-blue?style=for-the-badge)](#-license)
[![Platform](https://img.shields.io/badge/Platform-Linux%20%7C%20macOS-555?style=for-the-badge&logo=linux&logoColor=white)](#-quick-start)
[![PRs Welcome](https://img.shields.io/badge/PRs-welcome-brightgreen?style=for-the-badge)](CONTRIBUTING.md)

<p align="center">
  <a href="#-preview">Preview</a> •
  <a href="#-features">Features</a> •
  <a href="#-quick-start">Quick Start</a> •
  <a href="#%EF%B8%8F-writing-the-journal">Journal</a> •
  <a href="#%EF%B8%8F-commands">Commands</a> •
  <a href="#-editor-integration">Editor</a> •
  <a href="#-documentation">Docs</a>
</p>

</div>

---

## 🖼️ Preview

<div align="center">

![sb dash](docs/dash.png)

</div>

---

## ✨ Features

- **Journal in, structure out**: checkboxes, dates, estimates and `+projects` are parsed by Rust; the rest goes to the model in **one batched call** per changed note, as validated JSON.
- **Knowledge graph**: grand theme › theme › item, `[[links]]` with a reason, browsable in the terminal, in an offline HTML graph, in nvim or Obsidian.
- **Planning**: deterministic scheduler, incremental replanning, daily briefing and alerts.
- **Google Calendar & Tasks**: two-way task sync to your phone, work sessions in a dedicated calendar, plain-text events (`sb event "hackathon on nov 20 and 21"`).
- **Terminal dashboard**: past · today · future at a glance, GitHub-style activity, themes tree, braille graph. English & French, 9 themes shared with nvim.
- **Cheap and safe**: ~1.5k tokens per journal, unchanged notes cost nothing, daily budget, no tools for the model, every change undoable.

---

## 🚀 Quick Start

```sh
git clone https://github.com/jonathan-is-working/second-brain && cd second-brain
cargo install --path . --locked      # installs `sb`

sb init                              # creates ~/second-brain (or $SB_HOME)
$EDITOR "$(sb journal)"              # write today's journal
sb ingest                            # or keep `sb daemon` running
sb dash                              # open the dashboard
```

Try it on the example vault:

```sh
export SB_HOME=/tmp/sb-demo && sb init && cp examples/vault/journal/*.md $SB_HOME/vault/journal/
sb ingest && sb dash
```

> **Model:** uses your logged-in `claude` (default) or `codex` CLI, or an Anthropic API key. With `provider.kind = "none"`, everything deterministic still works.

---

## ✍️ Writing the journal

Write freely. This syntax is understood **without any model call**:

| You write | Result |
| :-- | :-- |
| `- [ ] Write report by Friday ~2h !! +Course` | task due Friday, 2h, priority 2, project *Course* |
| `- [x] Write report` | marked done |
| `Decision: …` · `Idea: …` · `TIL: …` | decision · idea · knowledge |
| `[[Name]]` | link to a project or concept |
| `tomorrow`, `next Thursday`, `in 3 days`, `2026-11-20`, `jeudi prochain`, `le 12 janvier` | resolved dates (English and French) |

Full cheatsheet (French): [docs/CHEATSHEET.md](docs/CHEATSHEET.md).

---

## ⌨️ Commands

| Command | Description |
| :-- | :-- |
| `sb dash` | Terminal dashboard (`?` for keys, `:` runs any command) |
| `sb ingest` | Process changed journals |
| `sb tasks` · `sb task add "…"` | List / manage tasks |
| `sb today` · `sb plan --apply` | Agenda · schedule work sessions |
| `sb hello` · `sb bye` | Morning routine (the day, important items first) · evening routine (evening pass, then you confirm each change). Both write what you have to say (see `sb draft`); nothing is sent |
| `sb draft "<situation>"` | One message written in your style: a Gmail draft for a mail, text to copy for Slack, Teams, LinkedIn or anything else; never sent |
| `sb search` · `sb ask` | Full-text search · questions about your notes |
| `sb synth` · `sb connect` | AI syntheses · link related ideas |
| `sb calendar auth` · `sb calendar sync` | Google Calendar & Tasks |
| `sb graph` | Interactive knowledge graph in the browser |
| `sb theme <name>` | Interface theme (dashboard + nvim) |
| `sb sync init <url>` · `sb sync` | Share the journal with the phone app (git, three-way merge) |
| `sb daemon` | Watch, sync and plan in the background |
| `sb serve` | Serve the web app and the authenticated API (runs the daemon's schedule too) |

Every command: `sb help`, or page 4 of the dashboard. AI commands only run when you ask.

---

## 🧩 Editor integration

- **nvim**: [contrib/nvim](contrib/nvim/README.md) opens the dashboard in a float, opens notes in place and follows the theme live.
- **Obsidian**: open `~/second-brain/vault` as a vault.
- **Any editor**: notes are plain Markdown; generated parts sit between `sb:begin` / `sb:end` markers.

---

## 📚 Documentation

| | |
| :-- | :-- |
| [Architecture & internals](docs/ARCHITECTURE.md) | memory model, guarantees, scheduler, providers, token costs, limitations |
| [Google Calendar & Tasks](docs/GOOGLE_CALENDAR.md) | one-time OAuth setup |
| [Accounts and mail](docs/MAIL.md) | Read-only Gmail: summaries and proposed tasks, nothing sent |
| [LinkedIn](docs/LINKEDIN.md) | Your own data through the data portability API (EEA/Switzerland), read only |
| [Calendars of your accounts](docs/AGENDAS.md) | Courses, exams, work calendars as busy time; changes detected |
| [Routines](docs/ROUTINES.md) | Sport, languages: recurring blocks placed before tasks |
| [Android setup and journal sync](docs/SYNC.md) | Connect the phone to your own service and sync the journal through Git |
| [Security](SECURITY.md) | what is stored where, what reaches the model |
| [Web app (PWA)](docs/WEB.md) | Today, evening validations, goals, bloc-notes, memory network and offline capture, on the computer or the phone |
| [Privacy](PRIVACY.md) | what the app does with Google data |
| [Changelog](CHANGELOG.md) | release notes |

---

## 🤝 Contributing

Issues and PRs are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md).

---

## 📜 License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.

<div align="center">
  <sub>Built with Rust, ratatui and SQLite. If it helps you think, consider starring the repository.</sub>
</div>
