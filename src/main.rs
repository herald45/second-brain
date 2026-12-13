use anyhow::{Context, Result};
use clap::{CommandFactory, Parser, Subcommand};
use second_brain::ui::Spinner;
use second_brain::{
    Brain, accounts, actions, agendas, briefing, calendar, connect, consolidate, daemon, graph, ingest, mail, planner,
    retrieval, sync, tasks,
};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "sb", version, about = "Autonomous, token-efficient second brain")]
struct Cli {
    /// Second Brain home (vault + data + config). Env: SB_HOME. Default: ~/second-brain
    #[arg(long, global = true, env = "SB_HOME")]
    home: Option<PathBuf>,
    /// Verbose logging
    #[arg(short, long, global = true)]
    verbose: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum SyncCmd {
    /// Make vault/journal a git repository synced with <url> (e.g. a private GitHub repo), then sync
    Init { url: String },
    /// Show the last sync result
    Status,
}

#[derive(Subcommand)]
enum Cmd {
    /// Serve the authenticated mobile API (set SB_API_TOKEN).
    Serve {
        #[arg(long, default_value = "127.0.0.1:8787")]
        bind: String,
        #[arg(long)]
        allowed_origin: Vec<String>,
        /// API only: do not run the daemon's schedule (evening pass, mail, calendars) in this process
        #[arg(long)]
        no_daemon: bool,
        /// Folder of the built web app (default: <home>/web when it exists)
        #[arg(long)]
        web: Option<PathBuf>,
    },
    /// Open the web UI in your browser (a fresh access token per run, or SB_API_TOKEN on a server)
    Web {
        #[arg(long, default_value = "127.0.0.1:7878")]
        bind: String,
        /// Print the URL without opening a browser
        #[arg(long)]
        no_open: bool,
        /// Extra browser origin allowed to call the API (e.g. the HTTPS address of a server)
        #[arg(long)]
        allowed_origin: Vec<String>,
    },
    /// Create the vault layout, config and database
    Init,
    /// Print (and create from template) the journal file for today
    Journal,
    /// Sync the journal with the phone app through git (commit, merge both sides, push)
    Sync {
        #[command(subcommand)]
        cmd: Option<SyncCmd>,
    },
    /// Process changed journals now (deterministic + batched model extraction)
    Ingest {
        /// Specific files (default: all journals; unchanged files are skipped)
        paths: Vec<PathBuf>,
        /// Use the heuristic extractor instead of the model
        #[arg(long)]
        offline: bool,
    },
    /// LLM synthesis of a day, week or month (built from the level below)
    Synth {
        /// day | week | month
        #[arg(default_value = "day")]
        period: String,
        /// Any date inside the period (YYYY-MM-DD or "yesterday", "last monday"…)
        #[arg(long)]
        date: Option<String>,
        /// Regenerate even if nothing changed
        #[arg(long)]
        force: bool,
        /// Print Markdown in the terminal instead of opening the reading page
        #[arg(long)]
        print: bool,
    },
    /// Show the theme tree: grand themes › themes › items
    Themes,
    /// Forget all learned knowledge and re-read journals from scratch (keeps journals, tasks, calendar)
    Reset {
        /// Confirm
        #[arg(long)]
        yes: bool,
    },
    /// List the interface themes, or apply one (dashboard + nvim): sb theme tokyonight-night
    Theme { name: Option<String> },
    /// Terminal dashboard: agenda, tasks, deadlines, recent knowledge, themes (keyboard-driven)
    Dash {
        /// Print one frame of tab N as text instead of starting the interactive view
        #[arg(long, hide = true)]
        preview: Option<u8>,
    },
    /// Add an event from plain text with one small model call: sb event "hackathon le 20 et 21 nov"
    Event {
        text: Vec<String>,
        /// Show what would be added without writing it
        #[arg(long)]
        dry_run: bool,
    },
    /// Remove the connection(s) between two items (undoable with `sb undo`)
    Unlink { a: String, b: String },
    /// Let the model reflect on everything known and link what belongs together
    Connect {
        /// Re-examine the whole graph even if nothing is new
        #[arg(long)]
        full: bool,
    },
    /// Forget what was learned from a journal and extract it again
    Reprocess { path: PathBuf },
    /// Write what the model extracted from each journal block as JSON Lines (stdout by default)
    Export {
        #[arg(long, short)]
        out: Option<PathBuf>,
    },
    /// Rebuild memory from an `sb export` file and the journals, with no model call
    Import { file: PathBuf },
    /// Run the background watcher/scheduler
    Daemon,
    /// Full-text search over memories, notes, tasks and journals (no model)
    Search {
        query: Vec<String>,
        #[arg(short, long, default_value_t = 8)]
        limit: usize,
    },
    /// Ask a question; structured questions are answered without a model
    Ask { question: Vec<String> },
    /// List tasks by deterministic priority
    Tasks {
        /// Include done/cancelled
        #[arg(long)]
        all: bool,
        /// Only deadlines in the next N days
        #[arg(long)]
        due: Option<i64>,
    },
    /// Task commands
    #[command(subcommand)]
    Task(TaskCmd),
    /// Connected accounts (Google…): list, add, connect
    #[command(subcommand)]
    Account(AccountCmd),
    /// Mail (read only): sync, read with the model, list, mark sensitive
    #[command(subcommand)]
    Mail(MailCmd),
    /// LinkedIn (read only, data portability API)
    #[command(subcommand)]
    Linkedin(LinkedinCmd),
    /// Show the agenda for today (or --date / tomorrow)
    Today {
        #[arg(long)]
        date: Option<String>,
    },
    /// Compute a schedule; shows a dry-run unless --apply
    Plan {
        #[arg(long)]
        apply: bool,
        /// Leave out of this plan: task ids and routine names, comma separated (`--skip 96,110,Sport`)
        #[arg(long, value_delimiter = ',')]
        skip: Vec<String>,
    },
    /// Generate the daily briefing into vault/summaries
    Briefing {
        #[arg(long)]
        date: Option<String>,
        /// Add a 2-3 sentence model-written focus note (1 call)
        #[arg(long)]
        llm: bool,
    },
    /// Morning routine: journals (no model), new mail and calendars (read only), then the
    /// day: important items first (meetings, evaluations, presentations, deliverables)
    Hello {
        /// Rules only, without the one model call
        #[arg(long)]
        no_llm: bool,
    },
    /// Evening routine: the evening pass (journals, mail, reply drafts), then calendar
    /// changes, proposals and tasks to confirm one by one; nothing is sent
    Bye {
        /// Without the evening synthesis call (the evening pass keeps its own)
        #[arg(long)]
        no_llm: bool,
    },
    /// Write what you have to say about a situation, in your style (one model call). A mail
    /// becomes a Gmail draft when the account allows it; any other channel is text to copy.
    /// Nothing is ever sent
    Draft {
        /// The situation, in your words: who, what, which channel
        situation: String,
        /// mail, slack, teams, linkedin or autre (default: guessed from the text)
        #[arg(long)]
        channel: Option<String>,
        /// Account to hold a mail draft (default: the first with the drafts service)
        #[arg(long)]
        account: Option<String>,
    },
    /// Process the bloc-notes now (vault/inbox/bloc-notes.md): only the text added since the last pass
    Pad,
    /// Evening recap now (no model): today's mail, calendar changes, tomorrow, what to prepare
    Evening {
        #[arg(long)]
        date: Option<String>,
    },
    /// Mark a work session done or missed
    Session {
        id: i64,
        #[arg(value_parser = ["done", "missed"])]
        status: String,
    },
    /// Move a planned work session (local time): sb move 42 "2026-12-14 10:00" 11:00
    Move {
        /// Session id (`sb task show <task>` lists them)
        id: i64,
        /// Start, "YYYY-MM-DD HH:MM"
        start: String,
        /// End, "HH:MM" (same day) or "YYYY-MM-DD HH:MM"
        end: String,
    },
    /// Google Calendar
    #[command(subcommand)]
    Calendar(CalCmd),
    /// Calendars of your accounts ([[calendars]]): read, list events and changes
    #[command(subcommand)]
    Agenda(AgendaCmd),
    /// Inspect memory
    Memory {
        /// profile | episodic | knowledge | decision | idea | goal
        #[arg(long)]
        kind: Option<String>,
        /// Retract a memory by id (explicit correction)
        #[arg(long)]
        retract: Option<i64>,
        /// Correct a memory by id: `--correct 12 "new text"` (the old one is kept as superseded)
        #[arg(long, num_args = 2, value_names = ["ID", "TEXT"], conflicts_with = "retract")]
        correct: Option<Vec<String>>,
        #[arg(short, long, default_value_t = 30)]
        limit: usize,
    },
    /// Erase what a journal block produced: the block, its memories, tasks, links and traces
    Forget {
        /// Every block containing this text (case-insensitive)
        #[arg(long, group = "what")]
        text: Option<String>,
        /// The block at this line: journal/2026-12-01.md:12
        #[arg(long, group = "what")]
        block: Option<String>,
        /// The block this memory came from
        #[arg(long, group = "what")]
        memory: Option<i64>,
        /// Do it (without it, only the plan is shown)
        #[arg(long)]
        yes: bool,
        /// Also delete database backups that still contain the text
        #[arg(long)]
        backups: bool,
    },
    /// Activity log of autonomous and manual actions
    Log {
        #[arg(short, long, default_value_t = 25)]
        limit: usize,
    },
    /// Undo an action from the log
    Undo { id: i64 },
    /// Memory maintenance: dedupe, repair notes, summaries, backup
    Consolidate {
        #[arg(long)]
        no_llm: bool,
    },
    /// Interactive knowledge graph (like Obsidian's) as a local HTML page
    Graph {
        /// Only write the file, don't open the browser
        #[arg(long)]
        no_open: bool,
        /// Recompute themes and links from the vault (contexte/themes.md, `theme:` / `liens:` headers)
        #[arg(long)]
        rebuild: bool,
        /// Output path (default: data/graph.html)
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Items of the types declared in config.toml: sb items, sb items book
    Items {
        /// A declared type name (default: a summary of every type)
        kind: Option<String>,
    },
    /// Token usage and efficiency statistics
    Stats,
    /// Health checks
    Doctor,
}

#[derive(Subcommand)]
enum TaskCmd {
    /// Add a task: "Write report by Friday ~2h !! +project"
    Add { text: Vec<String> },
    /// Mark task <id> done (undo: task reopen <id>, or sb undo)
    Done { id: i64 },
    /// Cancel task <id>
    Cancel { id: i64 },
    /// Reopen a done or cancelled task <id>
    Reopen { id: i64 },
    /// Turn a proposed ("maybe") task into a commitment
    Confirm { id: i64 },
    /// Edit task <id>: --title, --due, --est (minutes), --priority 1-4, --project
    Edit {
        id: i64,
        #[arg(long)]
        title: Option<String>,
        /// YYYY-MM-DD, a phrase like "next friday", or "none"
        #[arg(long)]
        due: Option<String>,
        /// minutes
        #[arg(long)]
        est: Option<i64>,
        /// 1 (urgent) .. 4 (low)
        #[arg(long)]
        priority: Option<i64>,
        #[arg(long)]
        project: Option<String>,
        /// Description (Markdown); "" removes it. Use `-` to type it in $EDITOR
        #[arg(long)]
        desc: Option<String>,
    },
    /// Show everything about task <id>: description, dates, sessions, source
    Show { id: i64 },
    /// Delete task <id> for good (also from Google); `sb undo` brings it back
    Delete { id: i64 },
}

#[derive(Subcommand)]
enum AgendaCmd {
    /// Calendars available in each account (names to put in [[calendars]])
    Calendars {
        #[arg(long)]
        account: Option<String>,
    },
    /// Read the configured calendars now (no model call)
    Sync,
    /// Write the planned sessions and routine blocks not yet in your calendars (nothing re-planned)
    Push,
    /// Events of the configured calendars
    List {
        #[arg(long, default_value_t = 7)]
        days: i64,
    },
    /// What changed in these calendars (moved, cancelled, new)
    Changes {
        #[arg(long, default_value_t = 7)]
        days: i64,
    },
    /// Add, move or cancel events by saying it (one small model call):
    /// sb agenda add "atelier jeudi 18h-20h" · "le cours de maths de lundi passe à mardi 10h"
    Add {
        #[arg(required = true)]
        text: Vec<String>,
        /// Calendar of new events: account/name (else the editable calendar of their kind)
        #[arg(long)]
        cal: Option<String>,
        /// Apply at once (still logged and undoable)
        #[arg(long)]
        yes: bool,
    },
    /// Revision tasks for the coming exams (kind = "exam"); --apply creates them
    Revise {
        #[arg(long)]
        apply: bool,
    },
    /// Calendar changes waiting for you (from mail, requests, the planner)
    Review,
    /// Apply proposals <id>... in Google (only calendars with edit = true)
    Accept {
        #[arg(value_parser = proposal_id, required = true)]
        ids: Vec<i64>,
    },
    /// Drop proposals <id>...
    Reject {
        #[arg(value_parser = proposal_id, required = true)]
        ids: Vec<i64>,
    },
}

fn proposal_id(v: &str) -> Result<i64, String> {
    v.strip_prefix('c').unwrap_or(v).parse().map_err(|_| format!("not a proposal id: {v}"))
}

#[derive(Subcommand)]
enum AccountCmd {
    /// List accounts, their services and whether they are connected
    List,
    /// Add an account to config.toml (then connect it with `sb account auth <id>`)
    Add {
        /// Short name: perso, pro, junior…
        id: String,
        /// Provider: google, slack, linkedin
        #[arg(long, default_value = "google")]
        kind: String,
        /// Services, comma separated: mail, calendar, drafts (linkedin: network)
        #[arg(long, default_value = "mail", value_delimiter = ',')]
        services: Vec<String>,
        /// Free description
        #[arg(long, default_value = "")]
        label: String,
    },
    /// Connect an account in the browser (read-only access for its services)
    Auth { id: String },
}

#[derive(Subcommand)]
enum LinkedinCmd {
    /// Read contacts and conversations (no model call); asks reply drafts for the
    /// messages waiting for one, written at the evening pass
    Sync {
        #[arg(long)]
        account: Option<String>,
    },
    /// Replies and follow-ups ready to copy into LinkedIn (nothing is ever sent by the app)
    Drafts,
    /// You sent this text yourself in LinkedIn (r12: reply, f3: follow-up): its text is erased
    Sent { reference: String },
    /// Drop this text (r12: reply, f3: follow-up): its text is erased
    Dismiss { reference: String },
    /// Propose tonight's follow-up now, if the week allows one (written at the evening pass)
    Followup {
        #[arg(long)]
        account: Option<String>,
    },
    /// Show what your LinkedIn data holds: entries and field names per domain, changelog
    /// events per kind. Nothing is stored or printed beyond that.
    Probe {
        /// The linkedin account (default: the only one)
        #[arg(long)]
        account: Option<String>,
        /// Snapshot domains to read (default: PROFILE, POSITIONS, CONNECTIONS, INBOX, INVITATIONS)
        #[arg(long, value_delimiter = ',')]
        domains: Vec<String>,
    },
}

#[derive(Subcommand)]
enum MailCmd {
    /// Fetch new mail of connected accounts (no model call)
    Sync {
        /// Only this account
        #[arg(long)]
        account: Option<String>,
    },
    /// Sort pending mail with the model: category, importance, summary, suggestions (batched)
    Process,
    /// List mail of the last days
    List {
        #[arg(long, default_value_t = 2)]
        days: i64,
        #[arg(long)]
        account: Option<String>,
        /// pending | done | skipped | sensitive | failed
        #[arg(long)]
        status: Option<String>,
        #[arg(long)]
        category: Option<String>,
        /// normal | low | doubt
        #[arg(long)]
        importance: Option<String>,
    },
    /// What waits for your answer: maybe-unimportant mail and suggested tasks/events
    Review,
    /// Accept suggestions <id>... (the task or dated event is created)
    Accept {
        #[arg(value_parser = suggestion_id)]
        ids: Vec<i64>,
    },
    /// Reject suggestions <id>...
    Reject {
        #[arg(value_parser = suggestion_id)]
        ids: Vec<i64>,
    },
    /// Mail <id> is unimportant; --sender / --pattern make it a lasting rule
    Low {
        id: i64,
        #[arg(long)]
        sender: bool,
        #[arg(long)]
        pattern: Option<String>,
    },
    /// Mail <id> matters; --sender / --pattern make it a lasting rule
    Keep {
        id: i64,
        #[arg(long)]
        sender: bool,
        #[arg(long)]
        pattern: Option<String>,
    },
    /// Put mail <id> in <category>; --sender / --pattern make it a lasting rule
    Move {
        id: i64,
        category: String,
        #[arg(long)]
        sender: bool,
        #[arg(long)]
        pattern: Option<String>,
    },
    /// Alerts from watched senders
    Alerts {
        #[arg(long, default_value_t = 7)]
        days: i64,
    },
    /// Sort stored mail again with the current rules (--refetch: re-read headers, no body)
    Reclassify {
        #[arg(long)]
        refetch: bool,
    },
    /// Mark mail <id> sensitive: details erased, never sent to the model
    Sensitive {
        id: i64,
        /// Also every past and future mail from the same sender
        #[arg(long)]
        sender: bool,
    },
    /// Accounts, last sync and counts
    Status,
}

#[derive(Subcommand)]
enum CalCmd {
    /// Connect Google Calendar (guided one-time setup, then browser login)
    Auth {
        /// Forget the stored OAuth client and run the setup again
        #[arg(long)]
        reset: bool,
        /// Also allow reading/deleting events in your own calendars (broad access, opt-in)
        #[arg(long)]
        events: bool,
    },
    /// List events of your calendar in a period (needs `auth --events`)
    Events {
        #[arg(long)]
        from: String,
        #[arg(long)]
        to: String,
        /// Only events whose title contains this (case/accent-insensitive)
        #[arg(long = "match")]
        pattern: Option<String>,
        #[arg(long, default_value = "primary")]
        calendar: String,
    },
    /// Delete events matching a title in a period: lists first, deletes with --yes (saved for restore)
    Delete {
        #[arg(long)]
        from: String,
        #[arg(long)]
        to: String,
        #[arg(long = "match")]
        pattern: String,
        #[arg(long, default_value = "primary")]
        calendar: String,
        #[arg(long)]
        yes: bool,
    },
    /// Recreate events saved by `delete`
    Restore { file: std::path::PathBuf },
    /// Add an all-day period (e.g. "Vacation") to the Second Brain calendar; no work is planned then
    Block {
        title: String,
        #[arg(long)]
        from: String,
        #[arg(long)]
        to: String,
        /// Monday to Friday only
        #[arg(long)]
        weekdays: bool,
    },
    /// Pull busy time & edits; push planned sessions with --push
    Sync {
        #[arg(long)]
        push: bool,
    },
}

fn main() {
    // Behave like a normal Unix CLI when piped into `head` etc. (no panic on EPIPE).
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    let cli = Cli::parse();
    let filter = if cli.verbose { "debug" } else { "info" };
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_env("SB_LOG").unwrap_or_else(|_| filter.into()))
        .with_writer(std::io::stderr)
        .with_target(false)
        .init();
    if let Err(e) = run(cli) {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

fn home(cli: &Cli) -> Result<PathBuf> {
    match &cli.home {
        Some(h) => Ok(h.clone()),
        None => Ok(PathBuf::from(std::env::var("HOME").context("HOME not set")?).join("second-brain")),
    }
}

fn parse_day(brain: &Brain, s: Option<&str>) -> Result<chrono::NaiveDate> {
    match s {
        None => Ok(brain.today()),
        Some(s) => second_brain::util::parse_date(s)
            .or_else(|| second_brain::dates::find_dates(s, brain.today()).first().map(|m| m.date))
            .with_context(|| format!("can't understand date '{s}'")),
    }
}

fn print_ingest(r: &ingest::IngestReport) {
    println!(
        "{} file(s) scanned, {} changed · {} new block(s), {} removed · {} deterministic, {} skipped · {} model call(s)",
        r.files_scanned,
        r.files_changed,
        r.new_blocks,
        r.removed_blocks,
        r.deterministic_blocks,
        r.skipped_blocks,
        r.llm_calls
    );
    let s = &r.stats;
    println!(
        "tasks: +{} created, {} updated · memories: +{} ({} superseded, {} duplicates skipped) · entities: +{} · notes written: {}",
        s.tasks_created,
        s.tasks_updated,
        s.memories_created,
        s.superseded,
        s.duplicates_skipped,
        s.entities_created,
        r.notes_written
    );
    if r.pending_left > 0 {
        println!("{} block(s) still pending (will retry)", r.pending_left);
    }
    for i in &s.ignored {
        println!("note: {i}");
    }
    for w in &r.warnings {
        println!("warning: {w}");
    }
    for x in &r.rejected {
        println!("rejected: {x}");
    }
}

fn run(cli: Cli) -> Result<()> {
    let home = home(&cli)?;
    if let Cmd::Init = cli.cmd {
        Brain::init(&home)?;
        println!("Initialized second brain at {}", home.display());
        println!("Edit {}/config.toml, then write in {}/vault/journal/YYYY-MM-DD.md", home.display(), home.display());
        return Ok(());
    }
    let mut brain = Brain::open(&home)?;
    let _operation = if matches!(
        cli.cmd,
        Cmd::Ingest { .. }
            | Cmd::Sync { .. }
            | Cmd::Synth { .. }
            | Cmd::Reset { .. }
            | Cmd::Event { .. }
            | Cmd::Unlink { .. }
            | Cmd::Connect { .. }
            | Cmd::Reprocess { .. }
            | Cmd::Import { .. }
            | Cmd::Ask { .. }
            | Cmd::Task(_)
            | Cmd::Plan { apply: true, .. }
            | Cmd::Briefing { .. }
            | Cmd::Hello { .. }
            | Cmd::Bye { .. }
            | Cmd::Draft { .. }
            | Cmd::Session { .. }
            | Cmd::Move { .. }
            | Cmd::Calendar(_)
            | Cmd::Agenda(_)
            | Cmd::Account(_)
            | Cmd::Mail(_)
            | Cmd::Linkedin(_)
            | Cmd::Memory { retract: Some(_), .. }
            | Cmd::Memory { correct: Some(_), .. }
            | Cmd::Forget { yes: true, .. }
            | Cmd::Undo { .. }
            | Cmd::Consolidate { .. }
    ) {
        Some(second_brain::server::operation_lock(&home)?)
    } else {
        None
    };
    let today = brain.today();
    match cli.cmd {
        Cmd::Init => unreachable!(),
        Cmd::Journal => {
            let p = brain.vault().join(format!("journal/{today}.md"));
            if !p.exists() {
                second_brain::util::atomic_write(&p, &format!("# {}\n\n", today.format("%A %d %B %Y")))?;
            }
            println!("{}", p.display());
        }
        Cmd::Ingest { paths, offline } => {
            if offline {
                brain.cfg.ingest.llm_extraction = false;
            }
            let sp = Spinner::start("Reading journals");
            let r = if paths.is_empty() { ingest::ingest_all(&brain)? } else { ingest::ingest_paths(&brain, &paths)? };
            sp.done(&format!("Ingested ({} model call(s))", r.llm_calls));
            print_ingest(&r);
            let m = mail_pass(&brain);
            match agendas::dedup::tidy(&brain) {
                Ok(lines) => lines.iter().for_each(|l| println!("{l}")),
                Err(e) => eprintln!("warning: duplicate check: {e:#}"),
            }
            auto_connect(&brain, r.stats.entities_created);
            if r.stats.tasks_created + r.stats.tasks_updated + m > 0 {
                google(&brain, true);
            }
        }
        Cmd::Serve { bind, allowed_origin, no_daemon, web } => {
            second_brain::server::run(&brain.home, &bind, allowed_origin, !no_daemon, web)?
        }
        Cmd::Web { bind, no_open, allowed_origin } => second_brain::server::serve(
            &brain.home,
            &bind,
            second_brain::server::Mode::Web { open: !no_open, origins: allowed_origin },
        )?,
        Cmd::Daemon => daemon::run(&mut brain)?,
        Cmd::Sync { cmd } => {
            let rep = match cmd {
                Some(SyncCmd::Init { url }) => sync::init(&brain, &url)?,
                Some(SyncCmd::Status) => {
                    match sync::status(&brain) {
                        sync::Status::Off => println!("journal sync: off (set up with `sb sync init <git url>`)"),
                        sync::Status::Ok { at } => println!("journal sync: ok, last {}", at.unwrap_or("never".into())),
                        sync::Status::Review(f) => {
                            println!("journal sync: ok, merged on both sides, check: {}", f.join(", "))
                        }
                        sync::Status::Error(e) => println!("journal sync: failing: {e}"),
                    }
                    return Ok(());
                }
                None => sync::sync(&brain)?,
            };
            println!("{}", rep.summary());
            if !rep.pulled.is_empty() {
                let paths: Vec<PathBuf> =
                    rep.pulled.into_iter().filter(|p| p.exists() && p.extension().is_some_and(|x| x == "md")).collect();
                let r = ingest::ingest_paths(&brain, &paths)?;
                println!("ingested {} changed file(s)", r.files_changed);
            }
        }
        Cmd::Synth { period, date, force, print } => {
            let p = second_brain::synth::Period::parse(&period)?;
            let d = parse_day(&brain, date.as_deref())?;
            let sp = Spinner::start("Synthesizing");
            let out = second_brain::synth::generate(&brain, p, d, force)?;
            drop(sp);
            use second_brain::synth::Outcome;
            let (md, note) = match out {
                Outcome::Written { path, markdown, calls } => {
                    (markdown, format!("written to {} ({calls} model call(s))", path.display()))
                }
                Outcome::Unchanged { path, markdown } => (
                    markdown,
                    format!("unchanged since last time - 0 model calls (--force to rewrite) · {}", path.display()),
                ),
                Outcome::Empty => {
                    println!("nothing captured in that period");
                    return Ok(());
                }
            };
            if print {
                println!("{md}\n\n{note}");
            } else {
                let page = second_brain::synth_page::write(&brain, Some((p, d)))?;
                println!("{note}\nopened {}", page.display());
                graph::open(&page);
            }
        }
        Cmd::Themes => {
            let tax = connect::taxonomy(&brain.conn)?;
            let ents = connect::entities(&brain.conn)?;
            // "To explore" resources hang from hubs (themes/areas) as memories.
            let mut res: std::collections::HashMap<String, Vec<String>> = Default::default();
            let mut st = brain.conn.prepare(
                "SELECT e.name, m.content FROM memories m JOIN memory_entities me ON me.memory_id=m.id
                 JOIN entities e ON e.id=me.entity_id WHERE m.kind='resource' AND m.status='active' AND e.kind IN ('area','theme')",
            )?;
            for row in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
                let (hub, content) = row?;
                res.entry(hub).or_default().push(content.split(" - ").next().unwrap_or(&content).to_string());
            }
            let explore =
                |hub: &str| -> String { res.get(hub).map(|v| format!("  🔗 {}", v.join(", "))).unwrap_or_default() };
            let under = |a: Option<&str>, t: Option<&str>| -> Vec<String> {
                ents.iter()
                    .filter(|e| e.area.as_deref() == a && e.theme.as_deref() == t)
                    .map(|e| format!("{} ({})", e.name, e.kind))
                    .collect()
            };
            if tax.areas.is_empty() && tax.unplaced == 0 {
                println!("no themes yet - write in your journal and run `sb ingest`");
            }
            for (area, (_, themes)) in &tax.areas {
                println!("■ {area}{}", explore(area));
                for t in themes.keys() {
                    println!("  ├─ {t}{}", explore(t));
                    for i in under(Some(area), Some(t)) {
                        println!("  │    · {i}");
                    }
                }
                for i in under(Some(area), None) {
                    println!("  · {i}");
                }
            }
            for t in tax.orphan_themes.keys() {
                println!("■ (no grand theme) › {t}");
                for i in under(None, Some(t)) {
                    println!("    · {i}");
                }
            }
            let un = under(None, None);
            if !un.is_empty() {
                println!("■ (unplaced) - run `sb connect` to place them");
                for i in un {
                    println!("  · {i}");
                }
            }
        }
        Cmd::Reset { yes } => {
            if !yes {
                println!(
                    "This forgets all learned knowledge (memories, themes, links, syntheses) and archives the generated notes."
                );
                println!(
                    "Kept: journals, tasks, work sessions, calendar connection, action log. A DB backup is made first."
                );
                println!("Run `sb reset --yes` to confirm, then `sb ingest` to re-read your journals.");
                return Ok(());
            }
            let r = consolidate::reset_knowledge(&brain)?;
            println!(
                "knowledge reset · backup: {} · {} note(s) moved to {}",
                r.backup, r.archived_notes, r.archive_dir
            );
            println!("now run `sb ingest` to re-read your journals");
        }
        Cmd::Theme { name } => {
            second_brain::theme::load(&brain);
            match name {
                None => {
                    let cur = second_brain::theme::current().name;
                    for t in second_brain::theme::THEMES {
                        println!("{} {:<18} {}", if t.name == cur { "›" } else { " " }, t.name, t.label);
                    }
                }
                Some(n) => {
                    let i = second_brain::theme::by_name(&n).with_context(|| {
                        let names: Vec<&str> = second_brain::theme::THEMES.iter().map(|t| t.name).collect();
                        format!("unknown theme '{n}' (one of: {})", names.join(", "))
                    })?;
                    let reached = second_brain::theme::set(&brain, i)?;
                    // Give the background notifier a moment before the process exits.
                    std::thread::sleep(std::time::Duration::from_millis(400));
                    println!("theme: {} (nvim instances notified: {reached})", second_brain::theme::current().label);
                }
            }
        }
        Cmd::Dash { preview: None } => second_brain::dash::run(&brain, command_list())?,
        Cmd::Dash { preview: Some(v) } => {
            print!("{}", second_brain::dash::preview(&brain, command_list(), v, 140, 42)?)
        }
        Cmd::Event { text, dry_run } => {
            let text = text.join(" ");
            anyhow::ensure!(!text.trim().is_empty(), "usage: sb event \"city hackathon on 20 and 21 nov 2026\"");
            let sp = Spinner::start("Understanding the date");
            let ev = second_brain::gcal_admin::understand(&brain, &text);
            drop(sp);
            let ev = ev?;
            println!("{}", ev.describe());
            if dry_run {
                println!("(dry run: nothing added)");
                return Ok(());
            }
            let be = calendar::Backend::google(&brain)?.context("calendar not connected: `sb calendar auth`")?;
            second_brain::gcal_admin::create(&brain, &be, &ev)?;
            println!("added to '{}'", brain.cfg.calendar.agent_calendar_name);
        }
        Cmd::Unlink { a, b } => {
            let id = |n: &str| -> Result<i64> {
                Ok(second_brain::memory::find_entity(&brain.conn, n)?
                    .with_context(|| format!("no item named '{n}'"))?
                    .0)
            };
            let (x, y) = (id(&a)?, id(&b)?);
            let tx = brain.conn.unchecked_transaction()?;
            let rows: Vec<second_brain::actions::LinkRow> = tx
                .prepare(
                    "SELECT src, dst, relation, block_id, created_at, why FROM links
                     WHERE (src=?1 AND dst=?2) OR (src=?2 AND dst=?1)",
                )?
                .query_map([x, y], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?
                .collect::<rusqlite::Result<_>>()?;
            if rows.is_empty() {
                println!("no connection between '{a}' and '{b}'");
                return Ok(());
            }
            tx.execute("DELETE FROM links WHERE (src=?1 AND dst=?2) OR (src=?2 AND dst=?1)", [x, y])?;
            tx.execute("UPDATE entities SET dirty=1 WHERE id IN (?1, ?2)", [x, y])?;
            second_brain::actions::log(
                &tx,
                "user",
                "unlink",
                &format!("{a} ↮ {b} ({} link(s))", rows.len()),
                Some(second_brain::actions::Undo::RestoreLinks { links: rows.clone() }),
            )?;
            tx.commit()?;
            second_brain::notes::regenerate_dirty(&brain)?;
            println!("removed {} link(s) between '{a}' and '{b}' (sb undo to restore)", rows.len());
        }
        Cmd::Connect { full } => {
            let sp = Spinner::start("Reflecting on your notes");
            let r = connect::run(&brain, full)?;
            if r.skipped {
                drop(sp);
                println!("nothing new to connect (use --full to re-examine everything)");
            } else {
                sp.done(&format!("{} new connection(s), {} item(s) placed in themes", r.links, r.placed));
                for x in &r.rejected {
                    println!("rejected: {x}");
                }
                println!("see them with `sb graph` · undo with `sb log` + `sb undo <id>`");
            }
        }
        Cmd::Reprocess { path } => {
            // reprocess() resolves "x.md", "journal/x.md", "vault/journal/x.md" or a real path.
            let sp = Spinner::start("Reprocessing");
            let r = ingest::reprocess(&brain, &path)?;
            sp.done(&format!("Reprocessed ({} model call(s))", r.ingest.llm_calls));
            println!("{} old memories retracted · {} empty entities archived", r.retracted, r.archived.len());
            print_ingest(&r.ingest);
            auto_connect(&brain, r.ingest.stats.entities_created.max(1));
            if r.ingest.stats.tasks_created + r.ingest.stats.tasks_updated > 0 {
                google(&brain, true);
            }
        }
        Cmd::Export { out } => {
            let n = match &out {
                Some(p) => {
                    let tmp = PathBuf::from(format!("{}.partial", p.display()));
                    let mut f = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
                    let n = second_brain::portable::export(&brain, &mut f)?;
                    std::io::Write::flush(&mut f)?;
                    drop(f);
                    std::fs::rename(&tmp, p)?;
                    n
                }
                None => second_brain::portable::export(&brain, &mut std::io::stdout().lock())?,
            };
            eprintln!("{n} block extraction(s) exported");
        }
        Cmd::Import { file } => {
            let input = std::io::BufReader::new(std::fs::File::open(&file)?);
            // Scan the journals without the model; import then attaches the extractions,
            // replays them and applies corrections, retractions and task states.
            brain.cfg.ingest.llm_extraction = false;
            let scan = ingest::ingest_all(&brain)?;
            let rep = second_brain::portable::import(&brain, input)?;
            println!(
                "{} imported · {} already there · {} no longer in the journals · {} block(s) replayed, 0 model calls",
                rep.imported, rep.skipped, rep.unmatched, rep.replayed
            );
            println!(
                "{} correction(s) · {} retraction(s) · {} task(s) updated · {} task(s) added · {} line(s) matched nothing",
                rep.corrections, rep.retractions, rep.tasks_updated, rep.tasks_added, rep.overlay_unmatched
            );
            for w in scan.warnings {
                eprintln!("warning: {w}");
            }
        }
        Cmd::Forget { text, block, memory, yes, backups } => {
            use second_brain::forget::{self, Selector};
            let sel = match (text, block, memory) {
                (Some(t), None, None) => Selector::Text(t),
                (None, Some(b), None) => {
                    let (path, line) =
                        b.rsplit_once(':').context("--block takes path:line, e.g. journal/2026-12-01.md:12")?;
                    Selector::Block { path: path.to_string(), line: line.parse().context("the line must be a number")? }
                }
                (None, None, Some(id)) => Selector::Memory(id),
                _ => anyhow::bail!("give one of --text, --block or --memory"),
            };
            let plan = forget::plan(&brain, &sel)?;
            if plan.blocks.is_empty() {
                println!("nothing matches");
                return Ok(());
            }
            for b in &plan.blocks {
                println!(
                    "{}:{}{} {}",
                    b.path,
                    b.line,
                    if b.present { "" } else { " (no longer in the file)" },
                    b.preview
                );
            }
            println!(
                "would erase {} block(s), {} memories, {} tasks, {} links, {} entities, plus log entries, cached answers and syntheses that quote them",
                plan.blocks.len(),
                plan.memories,
                plan.tasks,
                plan.links,
                plan.entities
            );
            if !yes {
                println!(
                    "nothing was changed; add --yes to erase (--backups to delete database backups holding the text)"
                );
                return Ok(());
            }
            let r = forget::run(&brain, &plan, backups)?;
            println!(
                "erased {} block(s), {} memories, {} tasks, {} links, {} entities, {} log entries, {} syntheses",
                r.blocks, r.memories, r.tasks, r.links, r.entities, r.actions, r.syntheses
            );
            for j in &r.journals_rewritten {
                println!("journal rewritten: {j}");
            }
            for n in &r.notes_deleted {
                println!("note deleted: {n}");
            }
            for n in &r.notes_stripped {
                println!("note kept (it has your own text), generated part removed: {n}");
            }
            if !r.items_rebuilt.is_empty() {
                println!("fields rebuilt: {}", r.items_rebuilt.join(", "));
            }
            if !r.remote_lists.is_empty() {
                println!("remains in Google Tasks (delete it there): {}", r.remote_lists.join(", "));
            }
            if !r.items_reset.is_empty() {
                println!("fields reset (they were merged from several mentions): {}", r.items_reset.join(", "));
            }
            for e in &r.errors {
                eprintln!("step failed after the erasure: {e}");
            }
            for b in &r.backups_deleted {
                println!("backup deleted: {b}");
            }
            for b in &r.backups_with_text {
                println!("backup still holds the text: data/backups/{b} (use --backups to delete)");
            }
            if let Some(g) = &r.git_notice {
                println!("{g}");
            }
            if r.failures.is_empty() && !r.errors.is_empty() {
                anyhow::bail!("erased, but {} later step(s) failed", r.errors.len());
            }
            if r.failures.is_empty() {
                println!("verified: the text is nowhere in the database or the vault");
            } else {
                for f in &r.failures {
                    eprintln!("NOT ERASED: {f}");
                }
                anyhow::bail!("{} place(s) still contain the text", r.failures.len());
            }
        }
        Cmd::Search { query, limit } => {
            let q = query.join(" ");
            let hits = retrieval::search(&brain, &q, limit, None)?;
            if hits.is_empty() {
                println!("no matches");
            }
            for h in hits {
                println!(
                    "[{}] {} - {}\n    {}",
                    h.kind.name(),
                    h.title,
                    h.source.unwrap_or_default(),
                    h.snippet.replace('\n', " ")
                );
            }
        }
        Cmd::Ask { question } => {
            let sp = Spinner::start("Thinking");
            let answer = retrieval::ask(&brain, &question.join(" "))?;
            drop(sp);
            print_answer(answer)
        }
        Cmd::Tasks { all, due } => {
            google(&brain, false);
            let rows = if let Some(d) = due {
                tasks::deadlines(&brain, d)?
            } else if all {
                tasks::query(&brain.conn, "1=1", &tasks::now_str(&brain))?
            } else {
                let mut v = tasks::ranked(&brain)?;
                v.extend(tasks::open_tasks(&brain)?.into_iter().filter(|t| t.kind == "deadline"));
                v
            };
            if rows.is_empty() {
                println!("no tasks");
            }
            for t in rows {
                println!("{}", tasks::fmt_row(&t, today));
            }
        }
        Cmd::Task(c) => {
            let msg = match c {
                TaskCmd::Add { text } => {
                    let s = tasks::add(&brain, &text.join(" "))?;
                    if s.tasks_created > 0 {
                        "task added".to_string()
                    } else {
                        format!("matched an existing task ({} updated)", s.tasks_updated)
                    }
                }
                TaskCmd::Done { id } => tasks::set_status(&brain, id, "done")?,
                TaskCmd::Cancel { id } => tasks::set_status(&brain, id, "cancelled")?,
                TaskCmd::Reopen { id } | TaskCmd::Confirm { id } => tasks::set_status(&brain, id, "open")?,
                TaskCmd::Edit { id, title, due, est, priority, project, desc } => {
                    let fields =
                        title.is_some() || due.is_some() || est.is_some() || priority.is_some() || project.is_some();
                    let mut msg = if fields {
                        tasks::edit(&brain, id, title, due, est, priority, project)?
                    } else {
                        String::new()
                    };
                    if let Some(d) = desc {
                        let text = if d == "-" { edit_in_editor(&brain, id)? } else { d };
                        let m = tasks::set_notes(&brain, id, &text)?;
                        msg = if msg.is_empty() { m } else { format!("{msg}\n{m}") };
                    }
                    anyhow::ensure!(
                        !msg.is_empty(),
                        "nothing to change: use --title, --due, --est, --priority, --project or --desc"
                    );
                    msg
                }
                TaskCmd::Show { id } => tasks::describe(&brain, id)?,
                TaskCmd::Delete { id } => tasks::delete(&brain, id)?,
            };
            println!("{msg}");
            google(&brain, true);
        }
        Cmd::Evening { date } => {
            let d = parse_day(&brain, date.as_deref())?;
            let (p, md) = second_brain::evening::generate(&brain, d)?;
            print!("{md}");
            println!("\n→ {}", p.display());
        }
        Cmd::Today { date } => {
            google(&brain, false);
            let d = parse_day(&brain, date.as_deref())?;
            print!("{}", planner::agenda_text(&brain, d)?);
        }
        Cmd::Plan { apply, skip } => {
            agenda_pass(&brain);
            let needs = agendas::revise::needs(&brain)?;
            if !needs.is_empty() {
                println!("{}", if apply { "Exam revision:" } else { "Exam revision (with --apply):" });
                for n in &needs {
                    println!("  + {}", n.describe());
                }
                if apply {
                    agendas::revise::apply(&brain, &needs)?;
                }
            }
            let mut diff = planner::compute(&brain)?;
            if !skip.is_empty() {
                diff.leave_out(&skip);
                println!("left out: {}", skip.join(", "));
            }
            println!("{}", if apply { "Applying plan:" } else { "Proposed plan (dry run - use --apply to commit):" });
            print!("{}", planner::diff_text(&brain, &diff));
            if apply {
                if !diff.is_empty() {
                    let created = planner::apply(&brain, &diff, "user")?;
                    println!("saved: {} new session(s); undo with `sb log` + `sb undo <id>`", created.len());
                }
                match calendar::Backend::google(&brain)? {
                    Some(be) => {
                        let sp = Spinner::start("Google Calendar");
                        let r = calendar::sync(&brain, &be, true)?;
                        sp.done("Calendar synced");
                        println!(
                            "calendar: {} event(s) created, {} removed in '{}'",
                            r.pushed, r.removed, brain.cfg.calendar.agent_calendar_name
                        );
                    }
                    None => println!("calendar not connected: sessions stored locally only"),
                }
                agenda_push(&brain);
            }
        }
        Cmd::Briefing { date, llm } => {
            let d = parse_day(&brain, date.as_deref())?;
            let sp = Spinner::start("Building briefing");
            let (p, md) = briefing::generate(&brain, d, llm)?;
            drop(sp);
            println!("{md}\nwritten to {}", p.display());
        }
        Cmd::Hello { no_llm } => {
            let mail_apis = connect_mail(&brain);
            let agenda_apis = connect_agendas(&brain);
            let mf =
                |id: &str| mail_apis.as_ref().and_then(|a| a.get(id)).map(|g| g.as_ref() as &dyn mail::gmail::MailApi);
            let af = |id: &str| agenda_apis.as_ref().and_then(|a| a.get(id)).map(|a| a as &dyn agendas::AgendaApi);
            let sp = Spinner::start("Bonjour");
            let r = second_brain::daily::hello(
                &mut brain,
                mail_apis.as_ref().map(|_| &mf as &mail::MailboxFor),
                agenda_apis.as_ref().map(|_| &af as &agendas::AgendaFor),
                !no_llm,
            )?;
            drop(sp);
            print!("{}", r.markdown);
            println!("\n{} model call(s) · nothing sent", r.llm_calls);
        }
        Cmd::Draft { situation, channel, account } => {
            if situation.trim().is_empty() {
                anyhow::bail!(
                    "describe the situation, e.g. sb draft \"remercier l'équipe pour la réunion de ce matin\""
                );
            }
            if let Some(c) = &channel
                && !second_brain::compose::CHANNELS.contains(&c.as_str())
            {
                anyhow::bail!("unknown channel {c} (mail, slack, teams, linkedin, autre)");
            }
            let mail_apis = connect_mail(&brain);
            let mf =
                |id: &str| mail_apis.as_ref().and_then(|a| a.get(id)).map(|g| g.as_ref() as &dyn mail::gmail::MailApi);
            let need = second_brain::compose::ask(&brain, &situation, channel.as_deref(), account.as_deref());
            let sp = Spinner::start("Brouillon");
            let r = second_brain::compose::run(
                &brain,
                vec![need],
                mail_apis.as_ref().map(|_| &mf as &mail::MailboxFor),
                "draft",
            )?;
            drop(sp);
            let md = second_brain::compose::render(&r);
            if md.is_empty() {
                println!("Aucun brouillon écrit (modèle indisponible ou rien à dire).");
            }
            print!("{md}");
            println!("\n{} model call(s) · nothing sent", r.llm_calls);
        }
        Cmd::Bye { no_llm } => {
            let mail_apis = connect_mail(&brain);
            let agenda_apis = connect_agendas(&brain);
            let mf =
                |id: &str| mail_apis.as_ref().and_then(|a| a.get(id)).map(|g| g.as_ref() as &dyn mail::gmail::MailApi);
            let af = |id: &str| agenda_apis.as_ref().and_then(|a| a.get(id)).map(|a| a as &dyn agendas::AgendaApi);
            let mut term = TermAsk { interactive: std::io::IsTerminal::is_terminal(&std::io::stdin()) };
            if !term.interactive {
                println!("(not a terminal: listing only, every item stays pending)");
            }
            let r = second_brain::daily::bye(
                &brain,
                mail_apis.as_ref().map(|_| &mf as &mail::MailboxFor),
                agenda_apis.as_ref().map(|_| &af as &agendas::AgendaFor),
                &mut term,
                !no_llm,
            )?;
            if r.plan_applied
                && let Some(be) = calendar::Backend::google(&brain)?
            {
                let r = calendar::sync(&brain, &be, true)?;
                println!("calendar: {} event(s) created, {} removed", r.pushed, r.removed);
            }
        }
        Cmd::Pad => {
            let r = second_brain::pad::evening(&brain)?;
            if r.is_empty() {
                println!("Bloc-notes: nothing new since the last pass.");
            } else {
                println!("{}", r.summary());
                for w in &r.warnings {
                    eprintln!("warning: {w}");
                }
                if let Some(note) = &r.note {
                    let rep = ingest::ingest_paths(&brain, &[brain.vault().join(note)])?;
                    println!("{note}: {} block(s), {} model call(s)", rep.new_blocks, rep.llm_calls);
                }
            }
        }
        Cmd::Session { id, status } => println!("{}", planner::mark_session(&brain, id, &status)?),
        Cmd::Move { id, start, end } => {
            let start = local_time(&brain, &start, None)?;
            let end = local_time(&brain, &end, Some(start.with_timezone(&brain.tz).date_naive()))?;
            let apis = if agendas::agenda_accounts(&brain).is_empty() {
                Default::default()
            } else {
                agendas::connect_all(&brain)?
            };
            let api_for = |a: &str| apis.get(a).map(|x| x as &dyn agendas::AgendaApi);
            println!("{}", agendas::push::move_session(&brain, &api_for, id, start, end)?);
            match calendar::Backend::google(&brain) {
                Ok(Some(be)) => match calendar::sync(&brain, &be, true) {
                    Ok(r) => println!("calendar: {} event(s) created, {} removed", r.pushed, r.removed),
                    Err(e) => eprintln!("warning: Second Brain calendar not updated: {e:#}"),
                },
                Ok(None) => {}
                Err(e) => eprintln!("warning: Second Brain calendar not updated: {e:#}"),
            }
        }
        Cmd::Account(c) => account_cmd(&brain, c)?,
        Cmd::Mail(c) => mail_cmd(&brain, c)?,
        Cmd::Linkedin(c) => linkedin_cmd(&brain, c)?,
        Cmd::Agenda(c) => agenda_cmd(&brain, c)?,
        Cmd::Calendar(c) => match c {
            CalCmd::Auth { reset, events } => {
                if events && !brain.cfg.calendar.events_access {
                    set_config_flag(&brain, "calendar", "events_access", "true")?;
                    brain.cfg.calendar.events_access = true;
                }
                calendar::authorize(&brain, reset)?;
                brain.cfg.calendar.enabled = true;
                let be = calendar::Backend::google(&brain)?.context("authorization stored but backend unavailable")?;
                let sp = Spinner::start("Setting up your calendar");
                calendar::agent_calendar(&brain, &be)?;
                let r = calendar::sync(&brain, &be, false)?;
                sp.done("Calendar connected");
                if brain.cfg.calendar.tasks_sync {
                    match second_brain::gtasks::sync(&brain, &be) {
                        Ok(t) => println!("{}", t.summary()),
                        Err(e) => eprintln!("warning: {e:#}"),
                    }
                }
                println!(
                    "Calendar '{}' ready · {} busy period(s) found in the next {} days.\nNext: `sb plan` then `sb plan --apply`.",
                    brain.cfg.calendar.agent_calendar_name, r.busy_intervals, brain.cfg.schedule.horizon_days
                );
            }
            CalCmd::Events { from, to, pattern, calendar: cal } => {
                let be = calendar::Backend::google(&brain)?.context("calendar not connected: `sb calendar auth`")?;
                let (f, t) = (parse_day(&brain, Some(&from))?, parse_day(&brain, Some(&to))?);
                let mut evs = second_brain::gcal_admin::list(&brain, &be, &cal, f, t)?;
                if let Some(p) = &pattern {
                    evs = second_brain::gcal_admin::matching(evs, p);
                }
                print_events(&evs);
            }
            CalCmd::Delete { from, to, pattern, calendar: cal, yes } => {
                let be = calendar::Backend::google(&brain)?.context("calendar not connected: `sb calendar auth`")?;
                let (f, t) = (parse_day(&brain, Some(&from))?, parse_day(&brain, Some(&to))?);
                let evs = second_brain::gcal_admin::matching(
                    second_brain::gcal_admin::list(&brain, &be, &cal, f, t)?,
                    &pattern,
                );
                print_events(&evs);
                if evs.is_empty() {
                    return Ok(());
                }
                if !yes {
                    println!(
                        "
nothing deleted: add --yes to delete these {} event(s)",
                        evs.len()
                    );
                    return Ok(());
                }
                let file = second_brain::gcal_admin::delete(&brain, &be, &evs)?;
                println!(
                    "
{} event(s) deleted · saved to {}
undo: sb calendar restore {}",
                    evs.len(),
                    file.display(),
                    file.display()
                );
            }
            CalCmd::Restore { file } => {
                let be = calendar::Backend::google(&brain)?.context("calendar not connected: `sb calendar auth`")?;
                println!("{} event(s) restored", second_brain::gcal_admin::restore(&brain, &be, &file)?);
            }
            CalCmd::Block { title, from, to, weekdays } => {
                let be = calendar::Backend::google(&brain)?.context("calendar not connected: `sb calendar auth`")?;
                let (f, t) = (parse_day(&brain, Some(&from))?, parse_day(&brain, Some(&to))?);
                second_brain::gcal_admin::block(&brain, &be, &title, f, t, weekdays)?;
                let n = second_brain::gcal_admin::days(f, t, weekdays).len();
                println!(
                    "'{title}' added to '{}' ({f} → {t}{}, {n} day(s) kept free of work sessions)",
                    brain.cfg.calendar.agent_calendar_name,
                    if weekdays { ", Mon-Fri" } else { "" }
                );
                if brain.cfg.autonomy.calendar_writes == "auto" {
                    for m in daemon::replan(&brain, Some(&be))? {
                        println!("{m}");
                    }
                }
            }
            CalCmd::Sync { push } => {
                let be = calendar::Backend::google(&brain)?
                    .context("calendar not connected (enable in config and run `sb calendar auth`)")?;
                let sp = Spinner::start("Google Calendar");
                let r = calendar::sync(&brain, &be, push)?;
                sp.done("Calendar synced");
                println!(
                    "{} busy period(s){} · your edits: {} deleted, {} moved · pushed {} · removed {}",
                    r.busy_intervals,
                    if r.busy_changed { " (changed)" } else { "" },
                    r.user_deleted,
                    r.user_moved,
                    r.pushed,
                    r.removed
                );
                if brain.cfg.calendar.tasks_sync {
                    let t = second_brain::gtasks::sync(&brain, &be)?;
                    println!("{}", t.summary());
                }
            }
        },
        Cmd::Memory { kind, retract, correct, limit } => {
            if let Some(args) = correct {
                let id: i64 = args[0].parse().context("the memory id must be a number")?;
                let new = second_brain::memory::correct(&brain, id, &args[1])?;
                second_brain::notes::regenerate_dirty(&brain)?;
                println!("memory #{id} corrected: now #{new}");
                return Ok(());
            }
            if let Some(id) = retract {
                second_brain::memory::retract(&brain, id)?;
                second_brain::notes::regenerate_dirty(&brain)?;
                println!("memory #{id} retracted");
                return Ok(());
            }
            let mut st = brain.conn.prepare(
                "SELECT m.id, m.kind, coalesce(m.key, (SELECT group_concat(e.name, ', ') FROM entities e JOIN memory_entities me ON me.entity_id=e.id WHERE me.memory_id=m.id), ''),
                   m.content, m.epistemic, coalesce(m.occurred_on,''), m.origin FROM memories m
                 WHERE m.status='active' AND (?1 IS NULL OR m.kind=?1) ORDER BY m.id DESC LIMIT ?2",
            )?;
            let rows = st.query_map(rusqlite::params![kind, limit as i64], |r| {
                Ok(format!(
                    "#{:<4} {:<9} [{}] {} ({}, {}, {})",
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?
                ))
            })?;
            for r in rows {
                println!("{}", r?);
            }
        }
        Cmd::Log { limit } => {
            for a in actions::recent(&brain.conn, limit)? {
                println!(
                    "#{:<5} {} {:<6} {:<22} {}{}",
                    a.id,
                    second_brain::util::parse_ts(&a.ts)
                        .map(|t| brain.local(t).format("%Y-%m-%d %H:%M").to_string())
                        .unwrap_or(a.ts.clone()),
                    a.actor,
                    a.kind,
                    a.summary,
                    if a.undone {
                        "  (undone)"
                    } else if a.undoable {
                        "  ↶"
                    } else {
                        ""
                    }
                );
            }
        }
        Cmd::Undo { id } if agendas::propose::is_agenda_action(&brain, id)? => {
            let apis = agendas::connect_all(&brain)?;
            let api_for = |a: &str| apis.get(a).map(|x| x as &dyn agendas::AgendaApi);
            let s = agendas::propose::undo(&brain, id, &api_for)?;
            agendas::sync(&brain, &api_for)?;
            println!("undone in Google Calendar: {s}");
        }
        Cmd::Undo { id } => {
            let s = actions::undo(&brain.conn, id)?;
            second_brain::notes::regenerate_dirty(&brain)?;
            println!("undone: {s}");
            agenda_push(&brain);
        }
        Cmd::Consolidate { no_llm } => {
            let sp = Spinner::start("Maintaining memory");
            let r = consolidate::run(&brain, !no_llm)?;
            sp.done("Maintenance finished");
            println!(
                "merged {} duplicate(s) · {} summary(ies) · {} note(s) repaired · {} written · backup: {}",
                r.duplicates_merged,
                r.summaries_updated,
                r.notes_repaired,
                r.notes_written,
                r.backup.unwrap_or_default()
            );
        }
        Cmd::Graph { no_open, out, rebuild } => {
            if rebuild {
                let r = second_brain::taxonomy::import_all(&brain, true)?;
                let n = second_brain::notes::regenerate_dirty(&brain)?;
                println!(
                    "From the vault: {} declared theme(s), {} note header(s), {} journal link(s) · {n} note(s) rewritten",
                    r.themes, r.notes, r.journal_links
                );
            }
            let sp = Spinner::start("Building knowledge graph");
            let (path, n, e) = graph::write(&brain, out.as_deref())?;
            sp.done(&format!("Graph: {n} nodes, {e} links"));
            println!("{}", path.display());
            if !no_open {
                graph::open(&path);
            }
        }
        Cmd::Items { kind } => items(&brain, kind.as_deref())?,
        Cmd::Stats => stats(&brain)?,
        Cmd::Doctor => doctor(&brain)?,
    }
    Ok(())
}

/// Open the task's description in $EDITOR and return the new text.
fn edit_in_editor(brain: &Brain, id: i64) -> Result<String> {
    let current: Option<String> = brain.conn.query_row("SELECT notes FROM tasks WHERE id=?1", [id], |r| r.get(0))?;
    let path = brain.home.join(format!("data/task-{id}.md"));
    second_brain::util::atomic_write(&path, current.as_deref().unwrap_or(""))?;
    let editor = std::env::var("VISUAL").or_else(|_| std::env::var("EDITOR")).unwrap_or_else(|_| "nvim".into());
    std::process::Command::new(editor).arg(&path).status()?;
    let text = std::fs::read_to_string(&path)?;
    let _ = std::fs::remove_file(&path);
    Ok(text)
}

/// Every sub-command (and nested one, e.g. "task add") with its description and full help,
/// for the dashboard palette and its Commandes page.
fn items(brain: &Brain, kind: Option<&str>) -> Result<()> {
    let types = &brain.cfg.types;
    if types.is_empty() {
        println!("no item types declared: add [[types]] to config.toml (see the commented example in it)");
        return Ok(());
    }
    let count = |t: &str| -> Result<i64> {
        Ok(brain.conn.query_row(
            "SELECT count(*) FROM items i JOIN entities e ON e.id=i.entity_id WHERE e.status='active' AND i.type=?1",
            [t],
            |r| r.get(0),
        )?)
    };
    let Some(kind) = kind else {
        for t in types {
            let prefix = t.prefix.as_deref().map(|p| format!("  ({p} …)")).unwrap_or_default();
            println!("{:<16} {:>4}{prefix}", t.plural(), count(&t.name)?);
        }
        return Ok(());
    };
    let def = types
        .iter()
        .find(|t| t.name == kind || t.plural().eq_ignore_ascii_case(kind) || t.label().eq_ignore_ascii_case(kind))
        .with_context(|| {
            format!(
                "unknown item type '{kind}' (declared: {})",
                types.iter().map(|t| t.name.as_str()).collect::<Vec<_>>().join(", ")
            )
        })?;
    let mut st = brain.conn.prepare(
        "SELECT e.id, e.name FROM items i JOIN entities e ON e.id=i.entity_id
         WHERE e.status='active' AND i.type=?1 ORDER BY i.updated_at DESC",
    )?;
    let rows: Vec<(i64, String)> =
        st.query_map([&def.name], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    if rows.is_empty() {
        println!("no {} yet", def.plural().to_lowercase());
    }
    for (id, name) in rows {
        let fields = second_brain::notes::item_fields(brain, id)?.map(|(_, f)| f).unwrap_or_default();
        let fields = fields.into_iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>().join(" · ");
        println!("{name}{}", if fields.is_empty() { String::new() } else { format!("  {fields}") });
    }
    Ok(())
}

fn command_list() -> Vec<(String, String, String)> {
    let mut out = vec![];
    let mut root = Cli::command();
    root.build();
    for c in root.get_subcommands() {
        let name = c.get_name();
        if matches!(name, "help" | "dash" | "daemon") || c.is_hide_set() {
            continue;
        }
        let about = c.get_about().map(|a| a.to_string()).unwrap_or_default();
        let subs: Vec<_> = c.get_subcommands().filter(|s| s.get_name() != "help").collect();
        if subs.is_empty() {
            let mut c = c.clone().bin_name(format!("sb {name}"));
            out.push((name.to_string(), about, c.render_long_help().to_string()));
        } else {
            for s in subs {
                let a = s.get_about().map(|a| a.to_string()).unwrap_or_default();
                let full = format!("{name} {}", s.get_name());
                let mut s = s.clone().bin_name(format!("sb {full}"));
                out.push((full, a, s.render_long_help().to_string()));
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn print_events(evs: &[second_brain::gcal_admin::Event]) {
    if evs.is_empty() {
        println!("no matching events");
    }
    for e in evs {
        println!("  {:<17} {}", e.when, e.title);
    }
    if !evs.is_empty() {
        println!("({} event(s))", evs.len());
    }
}

/// Set `key = value` inside `[section]` of config.toml (adds the line if missing).
fn set_config_flag(brain: &Brain, section: &str, key: &str, value: &str) -> Result<()> {
    let path = brain.home.join("config.toml");
    let text = std::fs::read_to_string(&path)?;
    let head = format!("[{section}]");
    let start = text.find(&head).with_context(|| format!("no {head} in config.toml"))?;
    let body_start = start + head.len();
    let end = text[body_start..].find("\n[").map(|i| body_start + i).unwrap_or(text.len());
    let section_text = &text[body_start..end];
    let new_section = match section_text.lines().position(|l| l.trim_start().starts_with(&format!("{key} "))) {
        Some(_) => section_text
            .lines()
            .map(|l| {
                if l.trim_start().starts_with(&format!("{key} ")) { format!("{key} = {value}") } else { l.to_string() }
            })
            .collect::<Vec<_>>()
            .join("\n"),
        None => format!("\n{key} = {value}{section_text}"),
    };
    second_brain::util::atomic_write(&path, &format!("{}{}{}", &text[..body_start], new_section, &text[end..]))?;
    Ok(())
}

/// Sync with Google (Tasks two-way, calendar sessions in auto mode) when connected.
/// Never fails the command: problems are shown as a warning.
fn account_cmd(brain: &Brain, c: AccountCmd) -> Result<()> {
    match c {
        AccountCmd::List => {
            if brain.cfg.accounts.is_empty() {
                println!("No account yet. Add one: sb account add perso --services mail");
            }
            for a in &brain.cfg.accounts {
                let mut state =
                    if accounts::is_connected(brain, &a.id) { "connected" } else { "not connected" }.to_string();
                if a.kind == second_brain::config::KIND_LINKEDIN
                    && let Ok(Some(t)) = second_brain::linkedin::token(brain, &a.id)
                {
                    let left = t.days_left(brain.now().timestamp());
                    state = if left < 0 { "token expired".into() } else { format!("connected, {left} days left") };
                }
                let label = if a.label.is_empty() { String::new() } else { format!(" · {}", a.label) };
                println!("{:<12} {:<7} {:<22} {state}{label}", a.id, a.kind, a.services.join(","));
            }
        }
        AccountCmd::Add { id, kind, mut services, label } => {
            if kind == second_brain::config::KIND_LINKEDIN && services == ["mail"] {
                services = vec![second_brain::config::SERVICE_NETWORK.into()];
            }
            let acct =
                second_brain::config::AccountConfig { id: id.clone(), kind, services, label, ..Default::default() };
            accounts::add(brain, &acct)?;
            println!(
                "Account '{id}' added to config.toml ({}).\nNext: sb account auth {id}",
                accounts::describe(brain, &acct)
            );
        }
        AccountCmd::Auth { id } => {
            accounts::authorize(brain, &id)?;
            if brain.cfg.account(&id).is_some_and(|a| a.kind == second_brain::config::KIND_LINKEDIN) {
                println!("Next: sb linkedin probe  (shows what your data holds, stores nothing)");
            }
            if brain.cfg.account(&id).is_some_and(|a| a.uses("mail")) {
                let days = if brain.cfg.account(&id).is_some_and(|a| a.kind == second_brain::config::KIND_SLACK) {
                    brain.cfg.mail.bootstrap_days.min(mail::slack::MAX_BOOTSTRAP_DAYS)
                } else {
                    brain.cfg.mail.bootstrap_days
                };
                println!("Next: sb mail sync --account {id}  (first sync reads {days} days)");
            }
        }
    }
    Ok(())
}

/// The linkedin account named, or the only one.
fn linkedin_account(brain: &Brain, account: Option<&str>) -> Result<String> {
    let ids: Vec<&str> = brain
        .cfg
        .accounts
        .iter()
        .filter(|a| a.kind == second_brain::config::KIND_LINKEDIN)
        .map(|a| a.id.as_str())
        .collect();
    Ok(match (account, ids.as_slice()) {
        (Some(a), _) if ids.contains(&a) => a.to_string(),
        (Some(a), _) => anyhow::bail!("'{a}' is not a linkedin account (see `sb account list`)"),
        (None, [one]) => one.to_string(),
        (None, []) => anyhow::bail!("no linkedin account: sb account add linkedin --kind linkedin"),
        (None, _) => anyhow::bail!("several linkedin accounts: choose one with --account"),
    })
}

fn linkedin_cmd(brain: &Brain, c: LinkedinCmd) -> Result<()> {
    use second_brain::linkedin::network;
    match c {
        LinkedinCmd::Sync { account } => {
            let id = linkedin_account(brain, account.as_deref())?;
            let api = second_brain::linkedin::connect(brain, &id)?;
            let (rep, _) = network::sync(brain, &id, &api)?;
            println!("LinkedIn '{id}': {} changelog event(s)", rep.events);
            if let Some(n) = rep.contacts {
                println!("- {n} contacts read");
            }
            match &rep.threads {
                Some(t) => println!(
                    "- {} conversations read; {} waiting for a reply (draft written at the evening pass); {} answered meanwhile",
                    t.threads, t.asked, t.answered
                ),
                None => println!("- inbox unchanged since the last reading"),
            }
            if rep.undated > 0 {
                println!("- {} message(s) left out: date not readable", rep.undated);
            }
            for w in rep.warnings {
                println!("warning: {w}");
            }
        }
        LinkedinCmd::Drafts => {
            let fr = brain.cfg.language.to_lowercase().starts_with("fr");
            let ready = network::ready(brain)?;
            if ready.is_empty() {
                println!("No LinkedIn text to copy.");
            }
            for d in ready {
                let company = if d.company.is_empty() { String::new() } else { format!(" ({})", d.company) };
                let why = match &d.reason {
                    None => "reply".to_string(),
                    Some(r) => second_brain::linkedin::followups::why(&r.reason, &r.detail, fr),
                };
                println!("{} {}{company} · {why}  ·  {}\n{}\n", network::ref_of(d.kind, d.id), d.peer, d.link, d.body);
            }
        }
        LinkedinCmd::Sent { ref reference } | LinkedinCmd::Dismiss { ref reference } => {
            let sent = matches!(c, LinkedinCmd::Sent { .. });
            let (kind, id) = network::parse_ref(reference)
                .with_context(|| format!("'{reference}' is not a reference (r12: reply, f3: follow-up)"))?;
            if !network::close(brain, kind, id, sent)? {
                anyhow::bail!("nothing ready under {reference} (see `sb linkedin drafts`)");
            }
            println!("{reference} {}; its text is erased.", if sent { "marked as sent" } else { "dropped" });
        }
        LinkedinCmd::Followup { account } => {
            let id = linkedin_account(brain, account.as_deref())?;
            match second_brain::linkedin::followups::pick(brain, &id)? {
                Some(p) => println!("Follow-up proposed ({p}); written at the evening pass."),
                None => println!(
                    "No follow-up tonight: the week's quota is reached, one was proposed today, or nobody fits."
                ),
            }
        }
        LinkedinCmd::Probe { account, domains } => {
            let id = linkedin_account(brain, account.as_deref())?;
            let api = second_brain::linkedin::connect(brain, &id)?;
            let domains: Vec<&str> = if domains.is_empty() {
                second_brain::linkedin::PROBE_DOMAINS.to_vec()
            } else {
                domains.iter().map(String::as_str).collect()
            };
            println!("Reading {} domains of '{id}' (read only, nothing stored)...", domains.len());
            let p = second_brain::linkedin::probe(&api, &domains, brain.now().timestamp_millis());
            for l in p.lines() {
                println!("{l}");
            }
        }
    }
    Ok(())
}

/// Questions of `sb bye` in the terminal; without one, everything stays pending.
/// "YYYY-MM-DD HH:MM" (or with a T), or "HH:MM" on `day`, read in the configured time zone.
fn local_time(brain: &Brain, s: &str, day: Option<chrono::NaiveDate>) -> Result<chrono::DateTime<chrono::Utc>> {
    use chrono::TimeZone;
    let s = s.trim().replace('T', " ");
    let naive = match (chrono::NaiveDateTime::parse_from_str(&s, "%Y-%m-%d %H:%M"), day) {
        (Ok(dt), _) => dt,
        (Err(_), Some(d)) => d.and_time(
            chrono::NaiveTime::parse_from_str(&s.replace('h', ":"), "%H:%M")
                .with_context(|| format!("bad time `{s}` (HH:MM)"))?,
        ),
        (Err(e), None) => anyhow::bail!("bad date `{s}` (YYYY-MM-DD HH:MM): {e}"),
    };
    let local = brain.tz.from_local_datetime(&naive).single().with_context(|| format!("ambiguous local time `{s}`"))?;
    Ok(local.with_timezone(&chrono::Utc))
}

struct TermAsk {
    interactive: bool,
}

impl second_brain::daily::Ask for TermAsk {
    fn say(&mut self, text: &str) {
        println!("{text}");
    }
    fn ask(&mut self, question: &str) -> second_brain::daily::Reply {
        use second_brain::daily::Reply;
        if !self.interactive {
            println!("- {question}");
            return Reply::Skip;
        }
        loop {
            print!("{question} [o]ui / [n]on / [p]asser / [q]uitter : ");
            let _ = std::io::Write::flush(&mut std::io::stdout());
            let mut line = String::new();
            if std::io::stdin().read_line(&mut line).unwrap_or(0) == 0 {
                return Reply::Quit;
            }
            match line.trim().to_lowercase().as_str() {
                "o" | "oui" | "y" | "yes" => return Reply::Yes,
                "n" | "non" | "no" => return Reply::No,
                "p" | "passer" | "s" | "skip" | "" => return Reply::Skip,
                "q" | "quitter" | "quit" => return Reply::Quit,
                _ => println!("o, n, p ou q"),
            }
        }
    }
}

/// Write sessions and routine blocks bound for your own calendars. Never fails the command.
fn agenda_push(brain: &Brain) {
    if agendas::agenda_accounts(brain).is_empty() {
        return;
    }
    let r = agendas::connect_all(brain)
        .and_then(|apis| agendas::push::push(brain, &|id| apis.get(id).map(|a| a as &dyn agendas::AgendaApi)));
    match r {
        Ok(r) => {
            if r.created + r.removed + r.renamed > 0 {
                println!(
                    "your calendars: {} event(s) created, {} renamed, {} removed",
                    r.created, r.renamed, r.removed
                );
            }
            for e in &r.errors {
                eprintln!("warning: {e}");
            }
        }
        Err(e) => eprintln!("warning: your calendars not updated: {e:#}"),
    }
}

/// Connected mailboxes, or None (no account, or connection failed: a warning is printed).
fn connect_mail(brain: &Brain) -> Option<mail::Mailboxes> {
    if !brain.cfg.mail.enabled || mail::mail_accounts(brain).is_empty() {
        return None;
    }
    match mail::connect_all(brain) {
        Ok(a) => Some(a),
        Err(e) => {
            eprintln!("warning: mail not read: {e:#}");
            None
        }
    }
}

/// Connected calendar accounts, or None (no account, or connection failed: a warning is printed).
fn connect_agendas(brain: &Brain) -> Option<std::collections::HashMap<String, agendas::GoogleAgenda>> {
    if agendas::agenda_accounts(brain).is_empty() {
        return None;
    }
    match agendas::connect_all(brain) {
        Ok(a) => Some(a),
        Err(e) => {
            eprintln!("warning: calendars not read: {e:#}");
            None
        }
    }
}

/// Read the configured calendars before planning. Never fails the command.
fn agenda_pass(brain: &Brain) {
    if agendas::agenda_accounts(brain).is_empty() {
        return;
    }
    let sp = Spinner::start("Calendars");
    let r = agendas::connect_all(brain)
        .and_then(|apis| agendas::sync(brain, &|id| apis.get(id).map(|a| a as &dyn agendas::AgendaApi)));
    drop(sp);
    match r {
        Ok(r) => {
            for c in r.calendars.iter().filter(|c| c.error.is_some()) {
                eprintln!("warning: calendar {}/{}: {}", c.account, c.name, c.error.as_deref().unwrap_or(""));
            }
            for c in &r.changes {
                println!("{}", agendas::change_line(brain, c));
            }
            for l in &r.tidied {
                println!("{l}");
            }
        }
        Err(e) => eprintln!("warning: calendars not read: {e:#}"),
    }
}

fn agenda_cmd(brain: &Brain, c: AgendaCmd) -> Result<()> {
    match c {
        AgendaCmd::Calendars { account } => {
            let ids: Vec<String> = match account {
                Some(a) => vec![a],
                None => brain.cfg.accounts.iter().filter(|a| a.uses("calendar")).map(|a| a.id.clone()).collect(),
            };
            if ids.is_empty() {
                println!(
                    "No account uses the calendar service. Add \"calendar\" to its services, then: sb account auth <id>"
                );
            }
            for id in ids {
                let Some(google) = accounts::google(brain, &id)? else {
                    println!("{id}: not connected (sb account auth {id})");
                    continue;
                };
                let missing = accounts::missing_scopes(brain, &id)?;
                if missing.iter().any(|s| s == accounts::CALENDAR_LIST) {
                    println!("{id}: calendar access not granted yet: sb account auth {id}");
                    continue;
                }
                let api = agendas::GoogleAgenda { google, tz: brain.tz };
                println!("{id}:");
                for cal in agendas::AgendaApi::calendars(&api)? {
                    let used = brain
                        .cfg
                        .calendars_of(&id)
                        .find(|c| agendas::resolve(std::slice::from_ref(&cal), &c.name).is_some());
                    let mark = match used {
                        Some(c) if c.edit => format!("  [{}, edit]", c.kind),
                        Some(c) if !c.titles => format!("  [{}, busy only]", c.kind),
                        Some(c) => format!("  [{}]", c.kind),
                        None => String::new(),
                    };
                    let name = if cal.primary { format!("{} (primary)", cal.name) } else { cal.name.clone() };
                    println!("  {:<32} {:<14}{mark}", name, cal.access);
                }
                if !missing.is_empty() {
                    println!("  note: the config needs more access than granted: sb account auth {id}");
                }
            }
        }
        AgendaCmd::Push => {
            agenda_push(brain);
            println!("done (only what is already planned; nothing re-planned)");
        }
        AgendaCmd::Sync => {
            if agendas::agenda_accounts(brain).is_empty() {
                println!(
                    "No calendar configured: add [[calendars]] entries to config.toml (see `sb agenda calendars`)."
                );
                return Ok(());
            }
            let apis = agendas::connect_all(brain)?;
            let r = agendas::sync(brain, &|id| apis.get(id).map(|a| a as &dyn agendas::AgendaApi))?;
            for c in &r.calendars {
                match &c.error {
                    Some(e) => eprintln!("{}/{}: {e}", c.account, c.name),
                    None => println!("{}/{}: {} event(s) · {} busy period(s)", c.account, c.name, c.events, c.busy),
                }
            }
            for c in &r.changes {
                println!("{}", agendas::change_line(brain, c));
            }
            if r.busy_changed {
                println!("Busy time changed: see `sb plan`.");
            }
        }
        AgendaCmd::List { days } => {
            let from = brain.day_start(brain.today());
            let evs = agendas::events_between(brain, from, from + chrono::Duration::days(days.max(1)))?;
            let mut day = String::new();
            for e in &evs {
                let d = brain.local(e.start).format("%a %d/%m").to_string();
                if d != day {
                    println!("{d}");
                    day = d;
                }
                let when = if e.all_day {
                    "all day    ".to_string()
                } else {
                    format!("{}-{}", brain.local(e.start).format("%H:%M"), brain.local(e.end).format("%H:%M"))
                };
                let place = e.location.as_deref().map(|l| format!(" · {l}")).unwrap_or_default();
                println!("  {when}  {}{place}  [{}/{}]", e.title, e.account, e.calendar);
            }
            if evs.is_empty() {
                println!("No event stored for these days (run `sb agenda sync`).");
            }
        }
        AgendaCmd::Add { text, cal, yes } => {
            let sp = Spinner::start("Understanding");
            let r = agendas::propose::understand(brain, &text.join(" "));
            drop(sp);
            let (drafts, errors) = r?;
            for e in &errors {
                eprintln!("not understood: {e}");
            }
            let ids = agendas::propose::queue_request(brain, &drafts, cal.as_deref())?;
            if ids.is_empty() {
                println!("Nothing to add.");
                return Ok(());
            }
            let apis = if yes { agendas::connect_all(brain)? } else { Default::default() };
            let api_for = |id: &str| apis.get(id).map(|a| a as &dyn agendas::AgendaApi);
            let mut applied = 0;
            for id in &ids {
                let Some(p) = agendas::propose::get(brain, *id)? else { continue };
                println!("  c{:<4} {}", id, agendas::propose::describe(brain, &p));
                if yes && p.note.is_none() {
                    match agendas::propose::accept(brain, *id, &api_for) {
                        Ok(s) => {
                            println!("        applied {s}");
                            applied += 1;
                        }
                        Err(e) => eprintln!("        c{id}: {e:#}"),
                    }
                }
            }
            if applied > 0 {
                agendas::sync(brain, &api_for)?;
            } else if !yes {
                println!(
                    "Apply with: sb agenda accept {}",
                    ids.iter().map(|i| format!("c{i}")).collect::<Vec<_>>().join(" ")
                );
            }
        }
        AgendaCmd::Revise { apply } => {
            let needs = agendas::revise::needs(brain)?;
            if needs.is_empty() {
                println!(
                    "Nothing to add (schedule.exam_revision_minutes = {}).",
                    brain.cfg.schedule.exam_revision_minutes
                );
            }
            for n in &needs {
                println!("  + {}", n.describe());
            }
            if apply && !needs.is_empty() {
                agendas::revise::apply(brain, &needs)?;
                println!("Created. Change one with `sb task edit <id> --est 60`; plan with `sb plan`.");
            } else if !needs.is_empty() {
                println!("Create them with: sb agenda revise --apply");
            }
        }
        AgendaCmd::Review => {
            let props = agendas::propose::pending(brain)?;
            if props.is_empty() {
                println!("No calendar change waiting.");
            } else {
                println!("Calendar changes (answer: sb agenda accept|reject <id>...):");
            }
            for p in &props {
                println!("  c{:<4} {}", p.id, agendas::propose::describe(brain, p));
            }
        }
        AgendaCmd::Accept { ids } => {
            let apis = agendas::connect_all(brain)?;
            let api_for = |id: &str| apis.get(id).map(|a| a as &dyn agendas::AgendaApi);
            let mut done = 0;
            for id in ids {
                match agendas::propose::accept(brain, id, &api_for) {
                    Ok(s) => {
                        println!("applied c{id}: {s}");
                        done += 1;
                    }
                    Err(e) => eprintln!("c{id}: {e:#}"),
                }
            }
            if done > 0 {
                agendas::sync(brain, &api_for)?;
            }
        }
        AgendaCmd::Reject { ids } => {
            for id in ids {
                agendas::propose::reject(brain, id)?;
                println!("rejected c{id}");
            }
        }
        AgendaCmd::Changes { days } => {
            let changes = agendas::changes_since(brain, brain.now() - chrono::Duration::days(days.max(1)))?;
            for c in &changes {
                println!("{}", agendas::change_line(brain, c));
            }
            if changes.is_empty() {
                println!("No change in the last {days} day(s).");
            }
        }
    }
    Ok(())
}

fn print_mail_sync(results: Vec<(String, Result<mail::SyncReport>)>) {
    for (id, r) in results {
        match r {
            Ok(r) => {
                let kind = if r.bootstrap {
                    " (first sync)"
                } else if r.resumed {
                    " (resumed after a long pause)"
                } else {
                    ""
                };
                println!(
                    "{id}{kind}: {} new · {} to read · {} low importance · {} sensitive · {} ignored · {} alert(s)",
                    r.fetched, r.pending, r.skipped, r.sensitive, r.ignored, r.alerts
                );
            }
            Err(e) => eprintln!("{id}: mail sync failed: {e:#}"),
        }
    }
}

fn print_mail_process(r: &mail::ProcessReport) {
    println!(
        "mail: {} sorted · {} model call(s) · {} suggestion(s) · {} calendar change(s) · {} to confirm · {} reply draft(s) · {} still pending",
        r.processed, r.llm_calls, r.suggestions, r.cal_proposals, r.doubts, r.drafts, r.pending_left
    );
    for w in &r.warnings {
        eprintln!("warning: {w}");
    }
    if !r.rejected.is_empty() {
        eprintln!("{} item(s) rejected by validation", r.rejected.len());
    }
    if r.suggestions + r.doubts + r.cal_proposals > 0 {
        println!("Answer with: sb mail review");
    }
}

fn run_mail_process(brain: &Brain, apis: &mail::Mailboxes) -> Result<mail::ProcessReport> {
    let sp = Spinner::start("Reading mail");
    let r = mail::process_pending(brain, &|id| apis.get(id).map(|g| g.as_ref()))?;
    drop(sp);
    Ok(r)
}

/// Mail part of `sb ingest`: sync then sort pending mail. Never fails the ingest.
/// Nothing reaches the tasks before `sb mail accept`, so it returns no change count.
fn mail_pass(brain: &Brain) -> usize {
    if mail::mail_accounts(brain).is_empty() || !brain.cfg.mail.enabled {
        return 0;
    }
    let res = (|| -> Result<()> {
        let apis = mail::connect_all(brain)?;
        if !apis.is_empty() {
            let sp = Spinner::start("Fetching mail");
            let results = mail::sync_all(brain, &apis);
            drop(sp);
            print_mail_sync(results);
        }
        let r = run_mail_process(brain, &apis)?;
        print_mail_process(&r);
        Ok(())
    })();
    if let Err(e) = res {
        eprintln!("warning: mail: {e:#}");
    }
    0
}

fn scope(sender: bool, pattern: Option<String>) -> Result<mail::Scope> {
    Ok(match (sender, pattern) {
        (true, Some(_)) => anyhow::bail!("choose --sender or --pattern, not both"),
        (true, None) => mail::Scope::Sender,
        (false, Some(p)) => mail::Scope::Subject(p),
        (false, None) => mail::Scope::Mail,
    })
}

/// A suggestion id as shown (`s12`) or bare (`12`).
fn suggestion_id(v: &str) -> Result<i64, String> {
    v.strip_prefix('s').unwrap_or(v).parse().map_err(|_| format!("not a suggestion id: {v}"))
}

fn print_mail_answer(n: usize, s: &mail::Scope) {
    match s {
        mail::Scope::Mail => println!("{n} mail updated."),
        _ => println!("Rule saved · {n} stored mail(s) updated · applies to future mail too."),
    }
}

fn mail_cmd(brain: &Brain, c: MailCmd) -> Result<()> {
    match c {
        MailCmd::Sync { account } => {
            let mut apis = mail::connect_all(brain)?;
            if let Some(a) = &account {
                anyhow::ensure!(
                    apis.contains_key(a),
                    "account '{a}' is not a connected mail account (sb account list)"
                );
                apis.retain(|k, _| k == a);
            }
            anyhow::ensure!(
                !apis.is_empty(),
                "no connected mail account: sb account add perso, then sb account auth perso"
            );
            let sp = Spinner::start("Fetching mail");
            let results = mail::sync_all(brain, &apis);
            drop(sp);
            print_mail_sync(results);
        }
        MailCmd::Process => {
            let apis = mail::connect_all(brain)?;
            let r = run_mail_process(brain, &apis)?;
            print_mail_process(&r);
        }
        MailCmd::List { days, account, status, category, importance } => {
            let since = brain.now() - chrono::Duration::days(days.max(1));
            let f = mail::ListFilter {
                account: account.as_deref(),
                status: status.as_deref(),
                category: category.as_deref(),
                importance: importance.as_deref(),
            };
            let rows = mail::list(brain, since, &f)?;
            if rows.is_empty() {
                println!("No mail in the last {days} day(s).");
            }
            for m in rows {
                let when = brain.local(m.received_at).format("%d/%m %H:%M");
                let who = if m.direction == "out" { format!("→ {}", m.recipients) } else { m.sender.clone() };
                let who = second_brain::util::truncate_chars(&who, 32);
                let text = if m.sensitive {
                    "(sensitive)".to_string()
                } else {
                    m.summary.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| m.subject.clone())
                };
                let mark = match (m.alert, m.importance.as_str()) {
                    (true, _) => "⚠ ",
                    (_, "doubt") => "? ",
                    (_, "low") => "· ",
                    _ => "  ",
                };
                let cat = m.category.as_deref().unwrap_or("-");
                let proj = m.project.map(|p| format!(" +{p}")).unwrap_or_default();
                println!("{mark}#{:<5} {when} [{}/{cat}] {:<32} {text} ({}){proj}", m.id, m.account, who, m.status);
            }
        }
        MailCmd::Review => {
            mail::expire_suggestions(brain)?;
            let doubts = mail::list(
                brain,
                chrono::DateTime::<chrono::Utc>::MIN_UTC,
                &mail::ListFilter { importance: Some("doubt"), ..Default::default() },
            )?;
            let sugg = mail::suggestions(brain)?;
            let cal: Vec<_> = agendas::propose::pending(brain)?.into_iter().filter(|p| p.origin == "mail").collect();
            if !cal.is_empty() {
                println!("Calendar changes read in mail (answer: sb agenda accept|reject <id>...):");
                for p in &cal {
                    println!("  c{:<4} {}", p.id, agendas::propose::describe(brain, p));
                }
            }
            if doubts.is_empty() && sugg.is_empty() && cal.is_empty() {
                println!("Nothing to confirm.");
            }
            if !doubts.is_empty() {
                println!("Maybe unimportant (answer: sb mail low|keep <id> [--sender | --pattern \"...\"]):");
                for m in doubts {
                    let text = m.summary.clone().unwrap_or_else(|| m.subject.clone());
                    println!(
                        "  #{:<5} [{}/{}] {} · {}",
                        m.id,
                        m.account,
                        m.category.as_deref().unwrap_or("-"),
                        second_brain::util::truncate_chars(&m.sender, 40),
                        text
                    );
                }
            }
            if !sugg.is_empty() {
                println!("Suggestions (answer: sb mail accept|reject <id>...):");
                for s in sugg {
                    println!(
                        "  s{:<4} {} · from mail #{} ({})",
                        s.id,
                        s.describe(),
                        s.message_id,
                        second_brain::util::truncate_chars(&s.mail_subject, 60)
                    );
                }
            }
        }
        MailCmd::Accept { ids } => {
            for id in ids {
                println!("accepted s{id}: {}", mail::accept(brain, id)?);
            }
            google(brain, true);
        }
        MailCmd::Reject { ids } => {
            for id in ids {
                mail::reject(brain, id)?;
                println!("rejected s{id}");
            }
        }
        MailCmd::Low { id, sender, pattern } => {
            let s = scope(sender, pattern)?;
            print_mail_answer(mail::answer(brain, id, Some("low"), None, s.clone())?, &s);
        }
        MailCmd::Keep { id, sender, pattern } => {
            let s = scope(sender, pattern)?;
            print_mail_answer(mail::answer(brain, id, Some("normal"), None, s.clone())?, &s);
        }
        MailCmd::Move { id, category, sender, pattern } => {
            let s = scope(sender, pattern)?;
            print_mail_answer(mail::answer(brain, id, None, Some(&category), s.clone())?, &s);
        }
        MailCmd::Alerts { days } => {
            let lines = mail::alert_lines(brain, brain.now() - chrono::Duration::days(days.max(1)))?;
            if lines.is_empty() {
                println!("No alert in the last {days} day(s).");
            }
            for l in lines {
                println!("⚠ {l}");
            }
        }
        MailCmd::Reclassify { refetch } => {
            let apis = if refetch { mail::connect_all(brain)? } else { Default::default() };
            let sp = Spinner::start("Sorting mail");
            let lookup = |id: &str| apis.get(id).map(|g| g.as_ref());
            let r = mail::reclassify(brain, if refetch { Some(&lookup) } else { None })?;
            drop(sp);
            println!(
                "{} mail(s) checked · {} changed · {} removed (ignored) · {} headers re-read · {} failed",
                r.checked, r.changed, r.removed, r.refetched, r.failed
            );
            for (cat, n) in mail::category_counts(brain, chrono::DateTime::<chrono::Utc>::MIN_UTC)? {
                println!("  {cat:<16} {n}");
            }
        }
        MailCmd::Sensitive { id, sender } => {
            let n = mail::mark_sensitive(brain, id, sender)?;
            println!("{n} mail(s) marked sensitive: details erased, never sent to the model.");
        }
        MailCmd::Status => {
            let st = mail::status(brain)?;
            if st.is_empty() {
                println!("No mail account. Add one: sb account add perso --services mail");
            }
            for a in st {
                let c: Vec<String> = a.counts.iter().map(|(s, n)| format!("{n} {s}")).collect();
                println!(
                    "{}: {} · last sync {} · {}",
                    a.id,
                    if a.connected { "connected" } else { "not connected (sb account auth)" },
                    a.last_sync.unwrap_or_else(|| "never".into()),
                    if c.is_empty() { "no mail yet".into() } else { c.join(", ") }
                );
            }
        }
    }
    Ok(())
}

fn google(brain: &Brain, changed: bool) {
    let be = match calendar::Backend::google(brain) {
        Ok(Some(be)) => be,
        Ok(None) => return,
        Err(e) => {
            eprintln!("warning: Google not available: {e:#}");
            return;
        }
    };
    let sp = Spinner::start("Syncing with Google");
    match daemon::sync_google(brain, &be, changed) {
        Ok(msgs) => {
            drop(sp);
            for m in msgs {
                println!("{m}");
            }
        }
        Err(e) => {
            drop(sp);
            eprintln!("warning: Google sync failed: {e:#}");
        }
    }
}

fn auto_connect(brain: &Brain, new_entities: usize) {
    if !brain.cfg.ingest.auto_connect || new_entities == 0 || !brain.provider.available() {
        return;
    }
    let sp = Spinner::start("Connecting with what you already know");
    match connect::run(brain, false) {
        Ok(r) if !r.skipped => {
            sp.done(&format!("{} new connection(s), {} item(s) placed in themes", r.links, r.placed))
        }
        Ok(_) => drop(sp),
        Err(e) => {
            drop(sp);
            eprintln!("warning: connection pass failed: {e:#}");
        }
    }
}

fn print_answer(answer: retrieval::Answer) {
    match answer {
        retrieval::Answer::Deterministic(s) => println!("{s}\n(answered from structured data - 0 model calls)"),
        retrieval::Answer::Model { text, sources, context_tokens } => {
            println!("{text}");
            if !sources.is_empty() {
                println!("\nsources: {}", sources.join(", "));
            }
            println!("(1 model call, ~{context_tokens} context tokens)");
        }
    }
}

fn stats(brain: &Brain) -> Result<()> {
    let report = second_brain::api_reads::usage(brain)?;
    println!("Model usage (all time):");
    for row in report.usage {
        let cost = row.cost_usd.map(|c| format!("${c:.4}")).unwrap_or("n/a (provider reports none)".into());
        println!(
            "  {:<12} {:<14} calls {:>4} (ok {}) · in {:>7} · out {:>6}{} · avg prompt ~{:.0} tok · API-equivalent {cost}",
            row.purpose,
            row.provider,
            row.calls,
            row.ok,
            row.input_tokens,
            row.output_tokens,
            if row.estimated > 0 { " (some estimated)" } else { "" },
            row.avg_context_tokens,
        );
    }
    let e = report.efficiency;
    println!("Efficiency:");
    println!(
        "  journals: {} · blocks: {} · handled without model: {} ({:.0}%)",
        e.journals,
        e.blocks,
        e.deterministic_blocks,
        if e.blocks > 0 { e.deterministic_blocks as f64 * 100.0 / e.blocks as f64 } else { 0.0 }
    );
    println!(
        "  extraction calls: {} · per journal: {:.2} · cache hits: {}",
        e.extraction_calls,
        if e.journals > 0 { e.extraction_calls as f64 / e.journals as f64 } else { 0.0 },
        e.cache_hits,
    );
    println!(
        "  memory: {} active memories, {} entities, {} open tasks, {} pending blocks",
        e.active_memories, e.entities, e.open_tasks, e.pending_blocks,
    );
    println!("Note: costs are API-equivalent estimates reported by the CLI, not subscription charges.");
    Ok(())
}

fn doctor(brain: &Brain) -> Result<()> {
    let c = &brain.conn;
    let ok = |b: bool| if b { "ok " } else { "FAIL" };
    let integrity: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    println!("[{}] database integrity: {integrity}", ok(integrity == "ok"));
    let fk: i64 = c.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| r.get(0))?;
    println!("[{}] foreign keys: {fk} violation(s)", ok(fk == 0));
    let fts: rusqlite::Result<()> = c.execute("INSERT INTO fts(fts) VALUES('integrity-check')", []).map(|_| ());
    println!("[{}] full-text index", ok(fts.is_ok()));
    for d in second_brain::brain::VAULT_DIRS {
        let p = brain.vault().join(d);
        println!("[{}] vault/{d}", ok(p.is_dir()));
    }
    let dirty: i64 = c.query_row("SELECT count(*) FROM entities WHERE dirty=1", [], |r| r.get(0))?;
    println!("[{}] notes in sync ({dirty} pending regeneration)", ok(dirty == 0));
    let pending: i64 =
        c.query_row("SELECT count(*) FROM blocks WHERE status='pending' AND present=1", [], |r| r.get(0))?;
    let failed: i64 = c.query_row("SELECT count(*) FROM blocks WHERE status='failed'", [], |r| r.get(0))?;
    println!("[{}] extraction queue: {pending} pending, {failed} failed", ok(failed == 0));
    let prov = &brain.provider;
    let avail = match prov {
        second_brain::inference::Provider::ClaudeCli { cmd, .. }
        | second_brain::inference::Provider::CodexCli { cmd, .. } => {
            std::process::Command::new(cmd).arg("--version").output().map(|o| o.status.success()).unwrap_or(false)
        }
        second_brain::inference::Provider::AnthropicApi { key_env, .. } => std::env::var(key_env).is_ok(),
        _ => false,
    };
    println!(
        "[{}] model provider: {} {} (deterministic features work without it)",
        ok(avail),
        prov.name(),
        prov.model()
    );
    let cal = brain.cfg.calendar.enabled;
    let tok = brain.secrets_dir().join("google_token.json").exists();
    println!(
        "[{}] calendar: {}",
        if cal && tok { "ok " } else { " -- " },
        if !cal {
            "paused (calendar.enabled = false)"
        } else if tok {
            "connected"
        } else {
            "not connected (optional: `sb calendar auth`)"
        }
    );
    let tasks_ok =
        matches!(calendar::Backend::google(brain), Ok(Some(calendar::Backend::Google(ref g))) if g.has_tasks_scope());
    println!(
        "[{}] google tasks: {}",
        if brain.cfg.calendar.tasks_sync && tasks_ok { "ok " } else { " -- " },
        if !brain.cfg.calendar.tasks_sync {
            "off (calendar.tasks_sync = false)"
        } else if tasks_ok {
            "two-way sync on"
        } else {
            "not authorized: enable the Tasks API, then `sb calendar auth`"
        }
    );
    let mode = brain.cfg.autonomy.calendar_writes.clone();
    println!("[ok ] autonomy: calendar writes = {mode}");
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn config_flag_is_added_then_replaced_inside_its_section() {
        let dir = tempfile::tempdir().unwrap();
        second_brain::Brain::init(dir.path()).unwrap();
        let brain = super::Brain::open(dir.path()).unwrap();
        super::set_config_flag(&brain, "calendar", "events_access", "true").unwrap();
        super::set_config_flag(&brain, "calendar", "events_access", "false").unwrap();
        let text = std::fs::read_to_string(dir.path().join("config.toml")).unwrap();
        assert_eq!(text.matches("events_access").count(), 1, "{text}");
        let cfg: second_brain::config::Config = toml::from_str(&text).unwrap();
        assert!(!cfg.calendar.events_access);
    }
}
