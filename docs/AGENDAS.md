# Calendars of your accounts

`sb calendar` manages the dedicated **Second Brain** calendar (work sessions).
`[[calendars]]` adds the calendars you already have in your Google accounts
(courses, exams, sport, employer…), so that:

- every listed calendar counts as **busy time**: work sessions are never planned
  over a course or a meeting;
- events are listed with their title, time and place (`sb agenda list`);
- changes between two reads are recorded: an event **moved**, **renamed**,
  **cancelled** or **new** (`sb agenda changes`, daemon messages).

This part only reads. Changing events (calendars with `edit = true`) comes with
the next step and always goes through dry-run, the actions log and `sb undo`.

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
