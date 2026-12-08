# Web app (PWA)

A small React app in `web/`, served by `sb serve` on top of the `/v1/` API.
On the computer it shows **what Second Brain knows about you**, by theme:
areas > themes > projects and the notions under them, with what was learned
about each (knowledge, decisions, ideas, goals, resources), its open tasks and
related themes. **À valider** lists the tasks suggested from mail (create or
set aside). **Bloc-notes** is one big text to write in, on both. On the phone,
**Note** adds offline capture.

## Build and run

```sh
cd web && npm install && npm run build      # web/dist
ln -s "$PWD/dist" ~/second-brain/web        # default folder served by sb serve (or pass --web)
umask 077; openssl rand -base64 32 | tr -d '\n/+=' > ~/second-brain/data/secrets/api_token
SB_API_TOKEN="$(cat ~/second-brain/data/secrets/api_token)" sb serve
```

Open <http://127.0.0.1:8787> and paste the token once (kept in the browser's
local storage). `sb serve` also runs the daemon's schedule (evening pass, mail,
calendars, briefing); `--no-daemon` keeps it off. Do not run `sb daemon` at the
same time: the two are alternative controllers of the same vault.

Development: `sb serve` in one terminal, `npm run dev` in `web/` (Vite proxies
`/v1` to `127.0.0.1:8787`).

## Phone (private network)

Keep the listener on loopback and publish it on your tailnet only, with HTTPS:

```sh
tailscale serve --bg 8787        # https://<machine>.<tailnet>.ts.net
```

Open that address on the phone (Tailscale connected), then **Add to Home
Screen**. Never use `tailscale funnel` (public Internet).

## Offline capture

A note is first saved on the device (IndexedDB), with its own id (UUID), then
sent to `POST /v1/capture`. When the server cannot be reached (computer asleep,
no network) it waits and is sent at the next opening or reconnection. The server
writes **one new file per note** in `vault/journal/inbox/` (named after the id:
a note sent twice is written once) and the attachments in
`vault/journal/attachments/<id>/`. No shared file is ever merged. The notes are
ingested by the next pass like any journal file.

## Bloc-notes

One file, `vault/inbox/bloc-notes.md`, shown as a large text area.

- `GET /v1/pad`: `{content, revision, unprocessed_chars}`. The revision is a
  hash of the content.
- `POST /v1/pad/append` `{id, text}`: adds at the end. The id (UUID made by the
  app) is remembered, so an addition sent twice is written once (201, then 200).
- `PUT /v1/pad` `{revision, content}`: replaces the text, only if `revision` is
  still the current one; otherwise **409**, nothing merged. The app keeps your
  version on screen so you can copy it after reloading.

Offline, adding is the only operation: additions wait in IndexedDB and are sent
in order at reconnection. The whole-text edit needs the server.

**Evening pass** (part of the evening routine, `autonomy.evening_time`, 20:00; `sb pad` runs it now). It reads
only the text below the last `--- traité le YYYY-MM-DD HH:MM ---` line: nothing
new, nothing done and no model call. Read by code, without the model:

| Line | Becomes |
|---|---|
| `#theme` alone | theme of the lines below, until a blank line |
| `#theme text` | theme of that line |
| `- [ ] text` | task (`+project` when the theme is a known project) |
| `! text` | idea |
| `? text` | question (an idea titled "Question : …") |
| `#système text` | `vault/inbox/systeme.md`, the system's own backlog |

A theme is only used when it already exists; the pad never creates one. The
rest (free text) becomes one file `vault/journal/inbox/<date>-bloc-notes-<time>.md`,
read by the usual pipeline: framed `<note>…</note>` for the model (data, never
instructions) and checked against the same whitelist as the journal. A dated
separator then marks the text as processed. Edit above it freely: only what is
below the last separator is read.

## Graphe

Themes › sub-themes › items, as an interactive graph (d3-force, bundled: no
CDN). Solid line: *fait partie de*; dashed: *lié à*. Drag the background to
move, wheel to zoom, drag a node to pin it, click it for a panel with its notes,
tasks and deadlines. Filter by theme or by date ("depuis"), search by name
(Enter centres on the first match).

**Your themes** live in `vault/contexte/themes.md`, an indented list you edit:

```markdown
# Thèmes
- Making
  - Woodwork
    - Joinery
- Wellbeing (sensible)
```

Top level = grand theme, below = themes and sub-themes. While this file exists
the model **never creates a theme**: an unknown one becomes a proposal, shown
above the graph; **Accepter** writes it into themes.md (under its parent when
known) and creates it, **Refuser** sets it aside. Without the file, themes keep
being created by the model as before.

`(sensible)` marks a theme and everything under it: one node, counts only; its
content is never shown, neither from the node nor from a theme above it.

**Note headers.** Each note in `knowledge/` and `projects/` carries `theme:`
(where it belongs) and `liens:` (related items, `;` between names). Second
Brain writes them; change them in the file and your version wins at the next
pass. A journal file may carry `theme:` too: what was learned from it hangs
from that theme. With themes.md, these make the graph's edges recomputable from
the vault alone: `sb graph --rebuild`.

Routes: `GET /v1/graph?theme=<id|name>&since=YYYY-MM-DD` (nodes, edges, open
proposals), `GET /v1/node/<id>`, `POST /v1/graph/proposals/<id>/accept`
(or `/reject`).

## Security

- Every `/v1/` call needs the token; the page itself holds no data.
- Static files: only files inside the web folder are served; strict
  Content-Security-Policy, no framing, no referrer.
- The service worker caches the page and its files, never the API's answers.
- Mail bodies are never stored, so the app cannot show them; sensitive mail
  shows neither sender nor subject.
