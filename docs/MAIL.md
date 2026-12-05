# Accounts and mail (read only)

Second Brain can read the mail of several Google accounts and turn it into
summaries, proposed tasks and dated deadlines. It **never sends, deletes or
labels mail**: the only scope asked is `gmail.readonly`, and the code only makes
GET requests.

## Accounts

Every account has a short id, a kind and the services used from it:

```toml
[[accounts]]
id = "perso"
kind = "google"
services = ["mail"]          # "calendar" = busy times only
label = "personal + school"  # optional
```

```sh
sb account add perso                       # or: --services mail,calendar --label "..."
sb account auth perso                      # browser consent, token in data/secrets/google_perso.json (600)
sb account list
```

The Google OAuth client is the one created for the calendar
([setup](GOOGLE_CALENDAR.md)). Enable the **Gmail API** once in the same Google
Cloud project. Add each Gmail address as a test user while the app is in
"Testing" mode (Google then asks to reconnect every 7 days).

Only `google` exists today; the account registry (`src/accounts.rs`) and the
`messages` table (`source` column) are built so other services can be added.

## What is stored

| Mail | Stored | Sent to the model |
|---|---|---|
| sender or recipient in `mail.exclude` | nothing | never |
| sender in `mail.sensitive` or marked with `sb mail sensitive` | sender and date only | never |
| newsletters (`List-Unsubscribe`), `mail.skip_categories` | metadata and Gmail's short snippet | never |
| everything else | metadata, then a one-sentence summary | once, at processing |

The body is **never stored**. It is downloaded again at processing time, quoted
replies and signatures removed, cut to `mail.body_chars`, and wrapped in
`<mail>…</mail>` as untrusted data (same rule as the journal: never
instructions). After processing, the snippet is erased and only the summary
stays.

From the model's answer only two kinds of items are accepted, through the same
validation as the journal: **tasks**, always created as *proposed*
(`sb task confirm <id>` to keep them), and **deadlines** with a date.

## Sync and processing

```sh
sb mail sync              # fetch new mail (no model call)
sb mail process           # summaries + tasks, batched (at most mail.max_calls_per_pass calls)
sb ingest                 # journal, then mail sync + processing
sb mail list --days 7     # --account perso --status pending
sb mail status
sb mail sensitive 42 --sender   # erase details, also for every mail from that sender
```

- First sync of an account: the last `mail.bootstrap_days` (default 60).
- Then only new messages since the stored checkpoint (Gmail `historyId`), never
  a full re-read. If the checkpoint expired (about a week without sync), reading
  resumes from the last sync date.
- The daemon fetches every `mail.sync_minutes` without the model; reading with
  the model happens in `sb ingest` / `sb mail process`.
- Without a model (`provider.kind = "none"`), mail stays pending.

## Configuration

```toml
[mail]
enabled = true
bootstrap_days = 60
exclude = ["example.com"]          # domain (and subdomains) or full address
sensitive = ["someone@example.org"]
skip_categories = ["CATEGORY_PROMOTIONS", "CATEGORY_SOCIAL", "CATEGORY_FORUMS"]
body_chars = 1500
max_calls_per_pass = 6
sync_minutes = 30

[mail.projects]                    # sender domain or address -> project
"example.edu" = "School"
```
