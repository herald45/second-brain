# Web app (PWA)

A small React app in `web-pwa/`, served by `sb serve` on top of the `/v1/` API. (`web/`
holds the upstream interface opened by `sb web`; both talk to the same API.)
The same app on the computer (side bar) and on the phone (tab bar, installable):

| View | What it shows |
|---|---|
| **Aujourd'hui** | What `sb hello` shows, read from the server without syncing and without the model: the important items (meetings, evaluations, presentations, deliverables) with their notes, the day's agenda, deadlines of the next 7 days, and mail as alerts, actions and counts per category (never a list of mail). The model note of this morning's `sb hello`, when it ran. |
| **Ce soir** | What `sb bye` asks, one item at a time: the plan (revision tasks and work sessions), event proposals, tasks suggested by mail, proposed tasks. *Oui* writes (logged, undone with `sb undo`), *Non* rejects, *Plus tard* leaves it pending. The day's reply drafts are listed, never sent. The evening synthesis appears once `sb bye` wrote it. |
| **Objectifs** | Each file of `vault/objectifs/`: due date, progress, milestones with the state of the task made from each. |
| **Bloc-notes** | One big text to write in; **Ranger et pousser** sorts it now and pushes the vault (below). |
| **Mémoire** | The memory as a network (below). |
| **Note** (phone) | Offline capture with attachments. |

Routes: `GET /v1/today`, `GET /v1/evening`, `GET /v1/objectives`; the answers go through
the job queue (`evening_plan` with the version shown, `agenda_accept`/`agenda_reject`,
`mail_accept`/`mail_reject`, `task_status`, `pad_push`).

## Build and run

```sh
cd web-pwa && npm install && npm run build  # web-pwa/dist
ln -s "$PWD/dist" ~/second-brain/web        # default folder served by sb serve (or pass --web)
scripts/sb-serve.sh                         # token from data/secrets/api_token (created if missing)
```

Open <http://127.0.0.1:8787> and paste the token (`data/secrets/api_token`) once
(kept in the browser's local storage).

**Start at login (macOS).** `scripts/macos-autostart.sh install` writes a
LaunchAgent (`~/Library/LaunchAgents/local.second-brain.serve.plist`) that runs
`scripts/sb-serve.sh` at login and restarts it if it stops; logs in
`data/logs/serve.log`. `status` and `uninstall` do what they say. Install the
current binary first (`cargo install --path .`): the agent runs the `sb` found
at install time, with the shell's `PATH` (the daemon needs `claude` and `git`). `sb serve` also runs the daemon's schedule (evening pass, mail,
calendars, briefing); `--no-daemon` keeps it off. Do not run `sb daemon` at the
same time: the two are alternative controllers of the same vault.

Development: `sb serve` in one terminal, `npm run dev` in `web-pwa/` (Vite proxies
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

**Ranger et pousser** (web) runs that pass now: saves the text if it was edited,
sends the waiting additions, sorts the new text (tasks, ideas, questions,
backlog, journal note), reads the note's explicit lines without the model (the
free text waits for the 20:00 pass: no call now), then runs the vault's own
`scripts/sync.sh` when there is one (pull, commit, push of the private vault).
Without that script nothing is pushed.

## Mémoire

The memory as a network (d3-force, drawn on a canvas, bundled: no CDN): areas,
themes, projects, goals, notions and ideas. A node grows with what is known
about it; a ring marks open tasks. Solid line: *fait partie de*; dashed: *lié à*.
Drag the background to move, wheel or pinch to zoom, drag a node to pin it,
hover to light its neighbours, click it for a panel with its notes, tasks,
deadlines and links (each opens its node). Search by name, show only the last
30 days, hide a kind from the legend.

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
  To show the last known *Aujourd'hui* and *Objectifs* offline, the app keeps
  their last answer in local storage, without the alerts of watched senders;
  *Ce soir* is never kept.
- Mail bodies are never stored, so the app cannot show them; sensitive mail
  shows neither sender nor subject.
