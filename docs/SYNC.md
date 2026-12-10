# Journal sync (PC ⇄ phone)

`vault/journal` can be a git repository shared with the phone app through a
private remote (e.g. a private GitHub repository). Both sides write the same
notes, offline or not; `sb` and the app sync them.

```sh
gh repo create second-brain-journal --private     # or any empty git remote
sb sync init git@github.com:<you>/second-brain-journal.git
sb sync            # by hand; the daemon syncs after each journal change and every 5 min
                   # (with autonomy.daemon_llm = false it syncs without any model call)
sb sync status
```

## How changes are merged

1. Local edits are committed (`pc: 2026-11-26 14:02 (1 file)`).
2. The other side's commits are fetched and joined with a **three-way merge**
   (common ancestor, mine, theirs): edits in different places of a note merge
   cleanly, as do the same new day created on both sides.
3. When both sides changed **the same lines**, `.gitattributes` (`merge=union`)
   keeps both versions one after the other: no conflict markers, nothing lost.
   The note is shown as "to check" (`sync ⚠` in the dashboard, `sb sync
   status`) until you edit it.
4. A note deleted on one side and edited on the other is kept.
5. The result is pushed; if the other side pushed in between, steps 2-5 repeat.

Every version stays in the git history (`git -C ~/second-brain/vault/journal log -p`).
Offline, commits pile up locally and leave at the next sync. `[sync] enabled = false`
pauses syncing.

## Remote clients

`sb serve` exposes the same pipeline over an authenticated HTTP API, for clients
that write the journal elsewhere (a phone app, a script). Set `SB_API_TOKEN` to a
random secret of at least 24 characters; the listener defaults to `127.0.0.1:8787`.
Mutations are durable jobs (`POST /v1/jobs`, then poll `GET /v1/jobs/<id>`); reads
are `GET /v1/<route>` (tasks, agenda, memories, notes, search…). An ingestion job
verifies the journal revision it was given, runs the same extraction as the CLI and
updates the vault and SQLite.

`sb serve` and `sb daemon` are alternative background controllers for one vault:
stop the daemon first, or run `sb web` beside it (see [SERVER.md](SERVER.md)).
`provider.kind = "none"` gives a first local check without any paid request.
