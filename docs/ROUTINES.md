# Routines

A routine is a recurring block (sport, a language, reading…) that the planner
places **before** tasks, in free time, for the next 7 days. Its blocks go to the
Second Brain calendar like work sessions, or to one of your own calendars.

```toml
[[routines]]
name = "Sport"
per_week = 3                    # sessions per week, Monday to Sunday
minutes = 90
rest_days = 1                   # at least one free day between two sessions
travel_minutes = 40             # each way: the block is 40 + 90 + 40 minutes
hours = ["daily 17:00-21:00"]   # when it may be placed ([schedule] syntax)

[[routines]]
name = "Language"
per_day = 1
minutes = 30                    # no hours: the work hours ([schedule] work_hours)
```

`sb plan` shows them (`+ Mon Dec 07 17:00-18:30  Sport (routine)`), `sb plan
--apply` stores them, and `sb today` lists them.

## How they are placed

- Free time = the routine's hours (or the work hours), minus protected time,
  busy time (every calendar of `[[calendars]]` included) and work sessions.
- Weekly routines first, spread over the days left in the week (one block a
  day at most, `rest_days` between two), then daily ones. A block starts in the
  first free slot that fits it whole.
- Tasks are then planned around the routine blocks.
- A day or a week without room is reported (`⚠ Sport: 1 block(s) found no free
  time in the week of 07/12`); nothing is squeezed in.

## Changing them

| You do | Result |
|---|---|
| delete a block in Google Calendar | cancelled, that time stays free, the week is completed elsewhere if possible |
| move a block in Google Calendar | the new time is kept |
| a new event over a block | the block is cancelled and placed again |
| remove the routine from the config | its future blocks are cancelled |
| `sb undo <id>` on a planning action | the blocks it created are cancelled |

A past block counts as done (delete the event if you skipped it).

## Revision before exams

```toml
[schedule]
exam_revision_minutes = 360   # 0: off (default)
exam_revision_days = 21
```

Each event of a calendar with `kind = "exam"` ([[calendars]]) in the next
`exam_revision_days` gets a task "Revise: <exam>" (in French with
`language = "fr"`), due the day before, estimated at `exam_revision_minutes`.
The planner then books its sessions in free time like any dated task.

- `sb plan` shows the tasks it would create; `sb plan --apply` creates them
  (the daemon does it only with `calendar_writes = "auto"`). `sb agenda revise
  --apply` creates them without applying the rest of the plan.
- Less (or more) time for one exam: `sb task edit <id> --est 60`.
- One task per exam: one you finish or cancel is never created again.
- When the exam moves, the open task's due date follows (logged, undoable).

## In your own calendars

By default routine blocks and work sessions go to the Second Brain calendar.
They can go to one of your calendars instead (a [[calendars]] entry with
`edit = true`, see [AGENDAS.md](AGENDAS.md)):

```toml
[[routines]]
name = "Sport"
calendar = "perso/Sport"

[schedule]
sessions_calendar = "work/Self study"                 # all work sessions
session_calendars = { "Side project" = "work/Projects" } # per project
```

- `sb plan --apply` writes them there (also `sb undo`, and the daemon in auto
  mode); a cancelled block's event is deleted.
- Moving or deleting one of them in Google works as in the Second Brain
  calendar: the new time is kept, a deleted block stays free.
- They are never counted as someone else's busy time, nor reported as calendar
  changes.

A prefix can mark work sessions placed at given hours (e.g. where you work then):

```toml
[schedule]
session_prefix = "LIB: "
session_prefix_hours = ["daily 10:00-21:00"]   # empty: every session
```

A session entirely within those hours is titled "LIB: <task>". Events already
written are renamed at the next push (also when the task is renamed).
