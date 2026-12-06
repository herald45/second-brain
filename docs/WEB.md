# Web app (PWA)

A small React app in `web/`, served by `sb serve` on top of the `/v1/` API.
On the computer it shows **what Second Brain knows about you**, by theme:
areas > themes > projects and the notions under them, with what was learned
about each (knowledge, decisions, ideas, goals, resources), its open tasks and
related themes. **À valider** lists the tasks suggested from mail (create or
set aside). On the phone, **Note** adds offline capture.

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

## Security

- Every `/v1/` call needs the token; the page itself holds no data.
- Static files: only files inside the web folder are served; strict
  Content-Security-Policy, no framing, no referrer.
- The service worker caches the page and its files, never the API's answers.
- Mail bodies are never stored, so the app cannot show them; sensitive mail
  shows neither sender nor subject.
