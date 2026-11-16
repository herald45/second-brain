# Privacy Policy

_Last updated: 2026-11-16_

Second Brain (`sb`) is a personal, local-first application. It runs entirely on
the computer of the person who installs it. There is no Second Brain server, no
account, no analytics and no telemetry.

## Google user data

When you connect Google (`sb calendar auth`), the app uses Google's APIs **only on
your behalf, from your own machine**:

| Scope | Used for |
|---|---|
| `calendar.freebusy` | reading *when* you are busy, so work sessions are never planned over your events |
| `calendar.app.created` | creating the dedicated "Second Brain" calendar and managing the events it adds there |
| `tasks` | two-way sync of the task lists the app created |
| `calendar.events` (optional, `--events`) | showing the titles of your own events in the dashboard and deleting events you explicitly ask it to delete |

- Google data is stored only in the local database and files on your computer
  (`~/second-brain` by default). OAuth tokens are kept in `data/secrets/`
  (file mode 600) and are never logged.
- Google data is **never sold, shared, or sent to any third party**, and is not
  used for advertising.
- Google data is not sent to a language model. Only new journal text you write is
  sent to the model provider you configure (or none, with `provider.kind = "none"`).
- The use of information received from Google APIs adheres to the
  [Google API Services User Data Policy](https://developers.google.com/terms/api-services-user-data-policy),
  including the Limited Use requirements.

## Revoking access and deleting data

- Revoke access at any time at <https://myaccount.google.com/permissions>, or run
  `sb calendar auth --reset`.
- Delete all local data by removing the Second Brain home directory
  (`~/second-brain` by default). Events and task lists the app created in your
  Google account can be deleted from Google Calendar / Google Tasks.

## Contact

Questions: open an issue at <https://github.com/jojorequiem/second-brain/issues>.
