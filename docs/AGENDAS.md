# Calendars of your accounts

`sb calendar` manages the dedicated **Second Brain** calendar (work sessions).
`[[calendars]]` adds the calendars you already have in your Google accounts
(courses, exams, sport, employer…), so that:

- every listed calendar counts as **busy time**: work sessions are never planned
  over a course or a meeting;
- events are listed with their title, time and place (`sb agenda list`);
- changes between two reads are recorded: an event **moved**, **renamed**,
  **cancelled** or **new** (`sb agenda changes`, daemon messages).

Changes are **proposals** first: nothing is written in Google before you
accept, only in calendars with `edit = true`, and every write can be undone.

## Setup

1. Give the account the calendar service: `services = ["mail", "calendar"]`.
2. Reconnect it so Google asks the new access: `sb account auth <id>`.
3. See the names of its calendars: `sb agenda calendars`.
4. List the ones to use:

```toml
[[calendars]]
account = "school"
name = "Courses"        # as shown in Google Calendar; "primary" = the main one
kind = "course"         # free label: course, exam, sport, work, other…

[[calendars]]
account = "work"
name = "Employer"
kind = "work"
titles = false          # busy time only: no title is ever read or stored
```

5. `sb agenda sync`, then `sb agenda list`.

Do not list the Second Brain calendar itself: `sb calendar sync` already reads it.

## Access asked to Google

Access follows the configuration, per account:

| Configuration of the account | Scopes |
|---|---|
| `calendar` service | `calendar.freebusy`, `calendar.calendarlist.readonly` (names) |
| a calendar with `titles = true` (default) | + `calendar.events.readonly` |
| a calendar with `edit = true` | `calendar.events` instead (read and change events) |

After a change of `[[calendars]]` that needs more access, `sb agenda calendars`
says so: run `sb account auth <id>` again.

## What is stored

- `busy` rows (`agenda:<account>/<calendar>`) for the planner: start, end, and
  the title only when `titles = true`. Events marked "free" in Google and
  all-day events do not block time.
- `cal_events`: title, place, times, kind of each event from yesterday to the
  planner horizon (six weeks at least), re-read at each sync. **The description
  is never stored.**
- `cal_changes`: what changed between two reads. The first read of a calendar
  records nothing. An event gone from the window is checked with Google: moved
  further away, or cancelled.

## When it runs

`sb agenda sync`, before `sb plan`, and in the daemon every
`autonomy.calendar_sync_minutes`. No model call. A calendar that fails (renamed,
account disconnected) is reported and keeps its last busy time; the others are
still read. A calendar removed from the config frees its time at the next read.

## Proposed changes

A proposal adds an event, moves one or cancels one. It comes from:

- **mail**: while sorting mail the model may report a timed event (course,
  exam, interview, meeting) or a change of an existing one (course moved,
  cancelled, new room). Private categories never give proposals;
- **your request**, in plain words (one small model call, French or English):

```sh
sb agenda add "atelier jeudi 18h-20h"
sb agenda add "le cours de maths de lundi passe à mardi 10h"
sb agenda add "team meeting friday 19:00" --cal work/primary --yes
```

  A new or moved event needs a time written in the request (the model is not
  trusted to invent one). `--cal account/name` forces the calendar of new
  events; `--yes` applies at once (still logged and undoable);
- the planner (sport, revision and work sessions, next step).

The model never chooses which event is meant. For a move or a cancellation the
code looks in the stored events of that day: same time (±5 min, or ±90 min),
shared title words ("Cours de maths" finds "MT09 - Maths"), same kind. No match,
or two equally good ones: the proposal says so and cannot be applied as is.
A new event goes to an editable calendar of its kind, preferably in the account
the mail arrived in.

```sh
sb agenda review            # also listed by sb mail review
sb agenda accept c3 c4      # written in Google, logged
sb agenda reject c5
sb undo <action id>         # puts the event back as it was (shown after accept)
```

- A move keeps the event's title and duration unless the source gives an end.
- A calendar with `edit = false` (or `titles = false`) is never written, even
  if a proposal points to it.
- Proposals about a day already past are dropped.
- The app's own writes are copied locally, so they are not reported as changes
  at the next read.

## No task for an event already in your calendars

A task whose title describes an event (it starts with *interview, meeting,
defence, workshop, session, visio…*, in French or English) or a dated deadline,
on a day where one of your calendars already has the matching event, is a
duplicate. After each calendar read and each ingestion, such open tasks are
cancelled (`sb undo` restores them) and such mail suggestions are dropped.

The match is made by code: same local day, a shared title word (accents and
endings forgiven: "entretien" ~ "entretient", not "entre"), and the same hour
when the title gives one ("19h"). When only the event word is shared, exactly
one event of that day must have it. A task *about* the event ("Prepare my
answers for the interview") is never touched.

A task whose title starts with the name of an event of its day is a duplicate
too, whatever its first word: "Summit26 in Lyon" for the all-day event
"SUMMIT 26" (spaces, case and accents ignored; names of 5 letters or more).
