# Accounts and mail (read only)

Second Brain reads the mail of several Google accounts, sorts it into
categories, raises alerts for watched senders, and suggests tasks and dated
events. It **never sends, deletes, archives or labels mail**: the scope asked
is `gmail.readonly`, the code only makes GET requests, and the sorting lives in
the local database. One opt-in exception: [reply drafts](#reply-drafts-optional),
created in Gmail and never sent.

## Accounts

```toml
[[accounts]]
id = "perso"
kind = "google"
services = ["mail"]
label = "personal + school"  # optional
```

```sh
sb account add perso        # or: --services mail --label "..."
sb account auth perso       # browser consent, token in data/secrets/google_perso.json (600)
sb account list
```

The Google OAuth client is the one created for the calendar
([setup](GOOGLE_CALENDAR.md)). Enable the **Gmail API** once in the same Google
Cloud project, and add each address as a test user while the app is in
"Testing" mode (Google then asks to reconnect every 7 days).

## Slack (read only)

A Slack workspace can be read like a mailbox: each top-level message of a
conversation you are in (channels, private channels, DMs, group DMs) is one
"mail", read with its thread replies. Sorting, the model pass, suggestions and
calendar proposals are the same as for mail. Only reading methods of the Slack
Web API are called: nothing is ever posted, edited or deleted.

```toml
[[accounts]]
id = "junior-slack"
kind = "slack"
services = ["mail"]
ignore_channels = ["2_chill", "allez-liker-le-post"]  # optional
# channels = ["pôle-dsi", "1_général"]                # optional: only these
```

```sh
sb account auth junior-slack   # paste a user token (xoxp-…), or set SB_SLACK_TOKEN
sb mail sync --account junior-slack
```

Create a Slack app in the workspace (api.slack.com/apps), add these **User
Token Scopes**: `channels:history groups:history im:history mpim:history
channels:read groups:read im:read mpim:read users:read users:read.email`,
install it and copy the *User OAuth Token*. It is stored in
`data/secrets/slack_<id>.token` (mode 600).

- The sender is the author's name and Slack email, so `[[mail.rules]]` `from`
  rules apply (`club.example` → a category). The subject is the first line of
  the message; the recipient is the conversation (`#pôle-dsi`, `DM Name`).
- The first sync reads at most 7 days back. Messages of fewer than 4 words with
  no replies ("ok", "merci"), joins and bot messages are skipped.
- Replies posted later in an already read thread are not read again.

## How mail is sorted

Rules first, without the model, in this order (first match wins):

| Step | Matched by | Result |
|---|---|---|
| 1. ignore | `mail.ignore` (sender), `mail.ignore_subjects`, drafts, spam | **not stored at all** |
| 2. sensitive | `mail.sensitive`, `sb mail sensitive --sender` | sender and date only, never sent to the model |
| 3. watched senders | `[[mail.watch]]` `from` | **alert**; `except` matches are low importance, no alert |
| 4. learned rules | your answers (`sb mail low/keep/move --sender/--pattern`) | importance / category |
| 5. configured rules | `[[mail.rules]]` | category (before the bulk test, so mailing lists keep it) |
| 6. bulk | `List-Unsubscribe`, `Precedence: bulk`, mailing-tool headers, `mail.skip_categories` | `newsletter`, low importance |
| 7. the rest | | read by the model, in batches |

A rule criterion matches a domain and its subdomains (`example.org`) or one
address (`a@example.org`). `delivered_to` reads `Delivered-To` and
`X-Original-To`: this is how mail forwarded from another box (e.g. a school
address) is recognized. `subject_prefix` ignores case and `Re:`/`Fwd:`/`TR:`.

The model returns per mail: a category from `[[mail.categories]]` (plus
`newsletter` and `other`), an importance, a one-sentence summary, the expected
action and its due date.

- `imp = "doubt"` (maybe unimportant, not sure): the mail waits in the review
  queue. Nothing is decided without your answer.
- Categories with `minimal = true` (health, family): a generic 2-5 word
  summary, no action, no suggestion.
- Tasks and dated events (exams, interviews, filing deadlines) are
  **suggestions**: nothing reaches your tasks, Google Tasks or the calendar
  before `sb mail accept`.
- Timed events and changes of existing ones (a course moved or cancelled)
  become **calendar proposals** (`c12`), applied with `sb agenda accept`
  ([details](AGENDAS.md#proposed-changes)).

```sh
sb mail review                       # what waits for you
sb mail accept s12 s13 / reject s14  # suggestions
sb mail low 42 --sender              # unimportant: this sender, now and later
sb mail keep 43 --pattern "weekly"   # important: subjects containing "weekly"
sb mail move 44 school --sender      # category
```

## Watched senders and alerts

```toml
[[mail.watch]]
name = "employer"            # also the category of these mails
from = ["example.com"]
except = ["[works council]"] # sender or subject fragments: low importance, no alert
summary_mode = "local"       # or "model"
```

- `local` (default): the alert shows sender, subject and date only. Nothing of
  these mails is sent to the model, their snippet is not even stored.
- `model`: the model writes the summary, the expected action and the due date.
  These mails go in their own batches, their answers are **never cached**, and
  a failed call is reported without its content. Switching back to `local`
  stops any queued one at once.

Alerts appear in the morning briefing (`## Mail alerts`, last 48 hours) after
the briefing's own model note, so they never reach the model there, and in
`sb mail alerts`. Mail you send to a watched sender gets the category, no alert.

## What is stored

The body is **never stored**. It is downloaded again at processing time,
quoted replies removed, cut to `mail.body_chars`, and wrapped in
`<mail>…</mail>` as untrusted data (same rule as the journal: never
instructions). Gmail's snippet is kept for ordinary mail until it is
processed, then erased: only the summary stays.

## Sync and processing

```sh
sb mail sync                # fetch new mail (no model call)
sb mail process             # sort pending mail with the model (at most mail.max_calls_per_pass calls)
sb ingest                   # journal, then mail sync + processing
sb mail reclassify          # sort stored mail again with the current rules (no model)
sb mail reclassify --refetch  # same, re-reading the headers (no body)
sb mail list --days 7       # --account --status --category --importance doubt
sb mail status
```

- First sync of an account: the last `mail.bootstrap_days` (default 60). Then
  only new messages since the stored checkpoint (Gmail `historyId`); if it
  expired, reading resumes from the last sync date.
- The daemon fetches every `mail.sync_minutes` without the model.
- `mail.max_calls_per_pass = 0` pauses the model for mail entirely.

## Configuration

```toml
[mail]
bootstrap_days = 60
ignore = ["attendance.example"]
ignore_subjects = ["sign-in sheet"]
sensitive = []
skip_categories = ["CATEGORY_PROMOTIONS", "CATEGORY_SOCIAL", "CATEGORY_FORUMS"]
body_chars = 1500
max_calls_per_pass = 6
sync_minutes = 30
skip_suggestions = ["trade fair"]   # suggestions about these topics are dropped
suggestion_days = 21                 # undated suggestions leave the queue after 21 days

[mail.projects]              # sender domain or address -> project
"example.edu" = "School"

[[mail.categories]]
id = "school"
description = "school news, campus, events"

[[mail.categories]]
id = "lists"
description = "mass mailing lists of the school"
suggest = false              # summaries only, never a task suggestion

[[mail.categories]]
id = "private"
description = "sport, appointments, family, health"
minimal = true

[[mail.rules]]
category = "school"
delivered_to = ["example.edu"]
subject_prefix = ["[news]"]
list_id = ["news.example.edu"]
# importance = "low"         # unimportant, never sent to the model
```

## Reply drafts (optional)

For an account with `"drafts"` in its services, the sorting marks the mail that
needs an answer; the evening pass then writes the replies in **one batched call**
(purpose `drafts`, with `provider.model_write` when set), each body read again and
wrapped in `<mail>` as untrusted data, and creates them in Gmail in the right
thread. Nothing
is ever sent: you read it in Gmail, then send or delete it. `sb bye` lists the
day's drafts by subject. Run by `sb bye`, the replies are written in the routine's
single drafts call, with the other messages you have to send (`crate::compose`,
see the cheatsheet). Until the account grants `gmail.compose`, written drafts wait
and are shown in the terminal. A watched sender gets drafts only with
`summary_mode = "model"`.

```toml
[[accounts]]
id = "perso"
services = ["mail", "drafts"]

[mail]
signature = "Your Name"                     # added at the end of each draft
drafts_skip_categories = ["lists"]          # never a draft for these categories
```

```sh
sb account auth perso      # once more, to grant gmail.compose
```

- Google has no "drafts only" scope: `gmail.compose` would also allow sending.
  The code only calls `POST /drafts`; it has no send path.
- No draft for watched senders, newsletters, minimal or skipped categories,
  low-importance mail, automatic senders (no-reply…), or mail you sent.
- The draft text is kept in the database only until Gmail has it, then erased.
  Each creation is logged (`sb log`); a failure is logged without its content.

## A short suggestion queue

Only what needs an answer waits in the queue. A suggestion is dropped (marked
rejected, kept as history) when:

- its date has passed;
- it comes from a newsletter, or from a category with `suggest = false`;
- its title or project contains one of `skip_suggestions`;
- it has no date and its mail is older than `suggestion_days`;
- it describes an event already in your calendars (see
  [Calendars](AGENDAS.md#no-task-for-an-event-already-in-your-calendars)).

The same checks run when the suggestion is made and each time the calendars are read.
