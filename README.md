<div align="center">

# 🧠 Second Brain

**Dictate or paste your day in plain text. Get tasks, typed memory, a knowledge graph and a planned week.**
Local-first, one model call per changed note, usable from the browser, the terminal or your editor.

[![CI](https://img.shields.io/github/actions/workflow/status/jonathan-is-working/second-brain/ci.yml?branch=main&style=for-the-badge&logo=githubactions&logoColor=white&label=CI)](https://github.com/jonathan-is-working/second-brain/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/Rust-1.88%2B-dea584?style=for-the-badge&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![License](https://img.shields.io/badge/License-MIT%20%2F%20Apache--2.0-blue?style=for-the-badge)](#license)

![Web UI](docs/web-today.png)

</div>

## Why

- **You only write.** A daily note in plain words, typed, dictated or pasted. No syntax, no forms, no folders.
- **The model reads it all.** One validated JSON call per *changed* note, about 1.5k tokens for a typical day, turns it into tasks, deadlines, knowledge, ideas and links. Claude CLI, Codex CLI, the Anthropic API or your own function.
- **Rust does the rest.** Validation, dates, planning, search, undo and the UIs need no model.
- **Plain files you own.** One SQLite file plus Obsidian-ready Markdown notes. Your journal is never modified; every change keeps its source line and can be undone.

## Quick start

```sh
git clone https://github.com/jonathan-is-working/second-brain && cd second-brain
cargo install --path . --locked   # installs `sb`
sb init                  # creates ~/second-brain (or $SB_HOME)
$EDITOR "$(sb journal)"  # write today
sb ingest                # or keep `sb daemon` running
sb web                   # browser UI   ·   sb dash: terminal UI
```

Try it on a fictional week first: `scripts/demo.sh /tmp/sb-demo && SB_HOME=/tmp/sb-demo sb web` (add `SB_DEMO_PROVIDER=none` to stay offline).

## Writing

Write the way you talk: "Need to send the quarterly report by Monday, it's urgent. Learned that SQLite WAL lets readers keep going while one writer commits." The model turns that into a task due Monday with priority 1 and a knowledge note on SQLite, keeping your words. Without a model (offline, or the daemon), new text waits and is read at the next `sb ingest`.

How a note is understood: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md#how-notes-are-understood).

## Interfaces

| | |
| :-- | :-- |
| `sb web` | today (deadlines, to-do, calendar: add, edit or remove events, drop a task on a day to set its deadline, plan the week), a calendar by day, week or month where events and work sessions are dragged to another time or resized, a free slot is dragged to create an event and a task is dropped on a day to get that deadline, journal editor, tasks as a list sorted by deadline or a board (today / week / month), knowledge tree, graph, collections, activity. Keyboard-first: `Ctrl K` command menu, `c` new task, `e` new event, `p` plan, `g l` calendar, `g` + letter to switch views, `?` for all shortcuts. Local only, fresh token per run. |
| `sb dash` | the same in the terminal, keyboard-driven, 9 themes shared with nvim. |
| editor | [nvim plugin](contrib/nvim/README.md), or open `~/second-brain/vault` in Obsidian. |
| `sb help` | every operation as a command: tasks, plan, search, ask, synth, undo, calendar, sync… |

<table>
<tr>
<td><img src="docs/web-command-menu.png" alt="Command menu"></td>
<td><img src="docs/web-board.png" alt="Task board"></td>
</tr>
<tr>
<td align="center"><sub><code>Ctrl K</code> command menu</sub></td>
<td align="center"><sub>tasks as a board</sub></td>
</tr>
</table>

<details>
<summary>More screenshots</summary>

![Calendar](docs/web-calendar.png)
![Terminal dashboard](docs/tui-dashboard.png)
![Knowledge graph](docs/web-graph.png)
![Journal editor](docs/web-journal.png)
![Knowledge tree](docs/web-knowledge.png)
![Collections](docs/web-collections.png)
![Terminal themes](docs/tui-themes.png)

</details>

## Make it yours

Everything is in `~/second-brain/config.toml`, every key optional:

```toml
[taxonomy]                 # how the model organises your knowledge
areas = ["Work", "Learning", "Health"]
about = "Freelance designer learning Spanish."

[provider]
kind = "claude"            # claude | codex | anthropic-api | none

[[types]]                  # track anything: books, recipes, clients…
name = "recipe"
fields = [{ name = "time", type = "number" }, { name = "verdict", type = "choice", choices = ["to try", "keeper"] }]
```

Declared types get notes, graph nodes, search, `sb items recipe` and a table in the web UI. More in [examples/types.toml](examples/types.toml). Google Calendar ([guide](docs/GOOGLE_CALENDAR.md)) and git sync for a phone ([guide](docs/SYNC.md)) stay off until you set them up.

## Build on it

[`crates/sb-memory`](crates/sb-memory/README.md) is the memory engine alone: Markdown notes in, dated and sourced evidence out, with history, corrections, verifiable erasure and a portable export. Bring any model, or none.

```rust
let mem = sb_memory::Memory::open(home, Some(Box::new(my_extractor)))?;
mem.ingest()?;
let ctx = mem.context("Where do I live?")?;   // give ctx.text to your model
```

Runnable: `cargo run -p sb-memory --example minimal`. Measured on LongMemEval and LoCoMo: [bench/README.md](bench/README.md).

`crates/sb-core` is the engine the `sb` app is built on (memory plus tasks, planner, graph, syntheses): `cargo run -p sb-core --example quickstart`. How it works, guarantees and token costs: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Docs

[Architecture](docs/ARCHITECTURE.md) · [Google Calendar](docs/GOOGLE_CALENDAR.md) · [Sync & phone](docs/SYNC.md) · [Server](docs/SERVER.md) · [Security](SECURITY.md) · [Privacy](PRIVACY.md) · [Changelog](CHANGELOG.md) · [Contributing](CONTRIBUTING.md)

## License

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
