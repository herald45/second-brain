//! Configuration loaded from `<home>/config.toml`. Every field has a default so
//! a minimal (even empty) config file works.

use anyhow::{Context, Result, bail};
use chrono::{NaiveTime, Weekday};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// IANA timezone used to interpret journal dates and working hours.
    pub timezone: String,
    /// Language of everything the model writes (names, summaries, syntheses): "fr", "en", …
    pub language: String,
    /// Language of the interface (dashboard, graph page, syntheses page): "en" (default) or "fr".
    /// The dashboard's L key switches it. (Generated content follows `language`.)
    #[serde(alias = "dashboard_language")]
    pub ui_language: String,
    /// Project that receives every task written without `+project` ("" = none).
    pub default_project: String,
    pub provider: ProviderConfig,
    pub budget: BudgetConfig,
    pub ingest: IngestConfig,
    pub schedule: ScheduleConfig,
    pub calendar: CalendarConfig,
    pub autonomy: AutonomyConfig,
    pub sync: SyncConfig,
    pub mail: MailConfig,
    /// LinkedIn network (`[linkedin]`): follow-up messages to keep in touch.
    pub linkedin: LinkedinConfig,
    /// Connected accounts (`[[accounts]]`): Google today, other services later.
    pub accounts: Vec<AccountConfig>,
    /// Calendars of connected accounts (`[[calendars]]`): busy time, events, edits.
    pub calendars: Vec<CalendarSource>,
    /// Recurring blocks placed by the planner before tasks (`[[routines]]`): sport, languages…
    pub routines: Vec<RoutineConfig>,
    pub taxonomy: TaxonomyConfig,
    pub reflection: ReflectionConfig,
    /// Item types this brain tracks beyond the built-in ones (`[[types]]`).
    pub types: Vec<crate::types::TypeDef>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            timezone: "UTC".into(),
            language: "en".into(),
            ui_language: "en".into(),
            default_project: String::new(),
            provider: ProviderConfig::default(),
            budget: BudgetConfig::default(),
            ingest: IngestConfig::default(),
            schedule: ScheduleConfig::default(),
            calendar: CalendarConfig::default(),
            autonomy: AutonomyConfig::default(),
            sync: SyncConfig::default(),
            mail: MailConfig::default(),
            linkedin: LinkedinConfig::default(),
            accounts: vec![],
            calendars: vec![],
            routines: vec![],
            taxonomy: TaxonomyConfig::default(),
            reflection: ReflectionConfig::default(),
            types: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ProviderConfig {
    /// `claude` | `codex` | `anthropic-api` | `none`
    pub kind: String,
    /// Model name passed to the provider (e.g. `haiku` for the Claude CLI): sorting and extraction.
    pub model: String,
    /// Model for writing (morning note, evening synthesis, reply drafts, syntheses):
    /// see `inference::WRITE_PURPOSES`. Empty: `model` for everything.
    pub model_write: String,
    pub timeout_secs: u64,
    /// Retries after a failed/malformed call (bounded; 0 disables retries).
    pub max_retries: u32,
    /// Override the executable path (defaults to `claude` / `codex` on PATH).
    pub command: Option<String>,
    /// Env var holding the API key for `anthropic-api`.
    pub api_key_env: String,
}

impl Default for ProviderConfig {
    fn default() -> Self {
        ProviderConfig {
            kind: "claude".into(),
            model: "haiku".into(),
            model_write: String::new(),
            timeout_secs: 120,
            max_retries: 1,
            command: None,
            api_key_env: "ANTHROPIC_API_KEY".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BudgetConfig {
    pub max_calls_per_day: u32,
    pub max_input_tokens_per_day: u64,
    /// Max estimated tokens of journal text per extraction call (batching).
    pub max_batch_tokens: usize,
    /// Max blocks per extraction call.
    pub max_batch_blocks: usize,
    /// Token budget for `ask` context sections.
    pub profile_tokens: usize,
    pub ops_tokens: usize,
    /// Evidence `ask` gives the model when the memory is too large to send whole:
    /// search results in rank order until this many tokens. On LongMemEval, answers
    /// are right 50% of the time with 800 tokens, 71% with 4k, 84% with 16k (the
    /// same as with the annotated evidence alone); see bench/results/answers-*.
    pub memory_tokens: usize,
    /// When every journal block fits in this many tokens, `ask` sends them all
    /// instead of searching (0 = always search). The benchmark's small-memory suite
    /// finds every piece of evidence this way, against 59% with search alone.
    pub whole_memory_tokens: usize,
    /// Size of the "what I already know" map sent with each extraction.
    pub knowledge_map_tokens: usize,
    /// Size of the map for the `connect` reflection pass.
    pub connect_map_tokens: usize,
}

impl Default for BudgetConfig {
    fn default() -> Self {
        BudgetConfig {
            max_calls_per_day: 40,
            max_input_tokens_per_day: 400_000,
            max_batch_tokens: 12000,
            max_batch_blocks: 300,
            profile_tokens: 200,
            ops_tokens: 400,
            memory_tokens: 16000,
            whole_memory_tokens: 16000,
            knowledge_map_tokens: 2500,
            connect_map_tokens: 8000,
        }
    }
}

/// How the model organises your knowledge. The defaults are neutral examples: set
/// your own domains here so the graph grows the way you think.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TaxonomyConfig {
    /// Ask the model to place every item in a grand theme › theme tree. Off by
    /// default: it costs output tokens and has not been shown to help retrieval.
    pub enabled: bool,
    /// Example grand themes (broad domains). Guidance, not a closed list.
    pub areas: Vec<String>,
    /// Example themes (sub-domains of a grand theme).
    pub themes: Vec<String>,
    /// One or two sentences about who writes the journal, given to the model as context.
    pub about: String,
    /// Extra extraction rules appended to the prompt, one sentence each.
    pub rules: Vec<String>,
}

impl Default for TaxonomyConfig {
    fn default() -> Self {
        let v = |xs: &[&str]| xs.iter().map(|x| x.to_string()).collect();
        TaxonomyConfig {
            enabled: false,
            areas: v(&["Work", "Learning", "Technology", "Health", "Finance", "Relationships", "Creativity"]),
            themes: v(&["Team meetings", "Reading notes", "Home lab", "Running", "Budgeting"]),
            about: String::new(),
            rules: Vec::new(),
        }
    }
}

/// Model passes that run on top of extraction during maintenance (`sb consolidate`,
/// the daemon). Off by default until the benchmark shows they pay for themselves;
/// `sb connect` still runs the connection pass on demand.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ReflectionConfig {
    /// Two-sentence model summary of concepts with many points (up to 3 calls per run).
    pub summaries: bool,
    /// Connection pass at the end of maintenance (up to 6 calls).
    pub connect: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct IngestConfig {
    /// Use the LLM for ambiguous natural language. When false (or provider
    /// `none`) a conservative heuristic extractor is used instead.
    pub llm_extraction: bool,
    /// Blocks with fewer words (and no date) are not sent to the model.
    pub min_block_words: usize,
    /// Extraction attempts per block before it is marked failed.
    pub max_attempts: u32,
    /// After an ingestion that created new items, run the connection agent (up to 6 calls).
    pub auto_connect: bool,
    /// Past `budget.knowledge_map_tokens`, spend one extra call per batch to pick the
    /// themes shown to the model. When false, the most recent items are shown instead.
    pub route_themes: bool,
}

impl Default for IngestConfig {
    fn default() -> Self {
        IngestConfig {
            llm_extraction: true,
            min_block_words: 1,
            max_attempts: 3,
            auto_connect: false,
            route_themes: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ScheduleConfig {
    /// e.g. `["mon-fri 09:00-12:30", "mon-fri 14:00-18:00", "sat 10:00-12:00"]`
    pub work_hours: Vec<String>,
    /// Time that must never be scheduled, same syntax.
    pub protected: Vec<String>,
    pub max_focus_minutes_per_day: i64,
    pub min_block_minutes: i64,
    pub max_block_minutes: i64,
    pub break_minutes: i64,
    pub horizon_days: i64,
    /// Used when a task has no stated estimate (flagged as assumed).
    pub default_estimate_minutes: i64,
    /// Max blocks of the same task per day.
    pub max_blocks_per_task_per_day: usize,
    /// Also book work sessions for tasks without a due date (off: only dated tasks reach the calendar).
    pub plan_undated: bool,
    /// Tasks that are only a message to send (see `tasks::is_message_task`) get no work
    /// session: the routines draft them instead.
    pub skip_message_tasks: bool,
    /// Revision time before each exam of a calendar with kind = "exam" (0: off).
    pub exam_revision_minutes: i64,
    /// Exams this many days ahead get their revision task.
    pub exam_revision_days: i64,
    /// Calendar of work sessions, "account/name" from [[calendars]] with edit = true
    /// (empty: the Second Brain calendar).
    pub sessions_calendar: String,
    /// Per project: calendar of its work sessions (overrides `sessions_calendar`).
    pub session_calendars: std::collections::BTreeMap<String, String>,
    /// Text put before the title of a work session that lies within `session_prefix_hours`.
    pub session_prefix: String,
    /// When `session_prefix` applies, `work_hours` syntax (empty: always).
    pub session_prefix_hours: Vec<String>,
    /// Work sessions written in your calendars as all-day events (marked free), the
    /// planned time at the start of the title ("10:00-11:00 · …"). Off: timed events.
    pub sessions_all_day: bool,
}

impl Default for ScheduleConfig {
    fn default() -> Self {
        ScheduleConfig {
            work_hours: vec!["mon-fri 09:00-12:30".into(), "mon-fri 14:00-18:00".into()],
            protected: vec![],
            max_focus_minutes_per_day: 300,
            min_block_minutes: 30,
            max_block_minutes: 90,
            break_minutes: 10,
            horizon_days: 14,
            plan_undated: false,
            skip_message_tasks: false,
            default_estimate_minutes: 60,
            max_blocks_per_task_per_day: 2,
            exam_revision_minutes: 0,
            exam_revision_days: 21,
            sessions_calendar: String::new(),
            session_calendars: Default::default(),
            session_prefix: String::new(),
            session_prefix_hours: vec![],
            sessions_all_day: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CalendarConfig {
    pub enabled: bool,
    pub client_id: String,
    /// Prefer env `SB_GOOGLE_CLIENT_SECRET`; kept here only if you accept that.
    pub client_secret: String,
    pub agent_calendar_name: String,
    /// Calendars whose busy times block scheduling (free/busy only).
    pub busy_calendars: Vec<String>,
    pub redirect_port: u16,
    /// Two-way sync of tasks with Google Tasks (phone + Calendar "Tasks" view).
    pub tasks_sync: bool,
    /// Google Tasks list for tasks without a project (projects get their own list).
    pub tasks_list_name: String,
    /// Opt-in: read/delete events in your own calendars (`sb calendar auth --events`).
    pub events_access: bool,
}

impl Default for CalendarConfig {
    fn default() -> Self {
        CalendarConfig {
            enabled: true,
            client_id: String::new(),
            client_secret: String::new(),
            agent_calendar_name: "Second Brain".into(),
            busy_calendars: vec!["primary".into()],
            redirect_port: 8765,
            tasks_sync: true,
            tasks_list_name: "Second Brain".into(),
            events_access: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AutonomyConfig {
    /// `dry-run`: the daemon only proposes plans. `auto`: it applies plans to
    /// the database and the dedicated agent calendar.
    pub calendar_writes: String,
    pub briefing_time: String,
    /// When the daily synthesis is written (weekly on Sundays, monthly on the last day).
    pub synthesis_time: String,
    pub maintenance_time: String,
    /// Evening routine: bloc-notes pass (new text only), the day's batch with the model
    /// (journal + mail, if `evening_llm`), then the evening recap. Formerly `pad_time`.
    #[serde(alias = "pad_time")]
    pub evening_time: String,
    /// With `daemon_llm = false`, still allow the model during the evening routine only
    /// (one batched pass a day, incremental).
    pub evening_llm: bool,
    pub calendar_sync_minutes: u64,
    pub debounce_secs: u64,
    /// false: the daemon never calls the model. It still syncs the journal, Google and
    /// tasks, and reads the explicit syntax; the rest waits for a manual `sb ingest`.
    pub daemon_llm: bool,
    /// Optional argv for notifications, message appended as last arg,
    /// e.g. `["notify-send", "Second Brain"]`. Never run through a shell.
    pub notify_command: Vec<String>,
}

impl Default for AutonomyConfig {
    fn default() -> Self {
        AutonomyConfig {
            calendar_writes: "dry-run".into(),
            briefing_time: "07:00".into(),
            synthesis_time: "21:30".into(),
            maintenance_time: "03:00".into(),
            evening_time: "20:00".into(),
            evening_llm: true,
            calendar_sync_minutes: 15,
            debounce_secs: 3,
            daemon_llm: true,
            notify_command: vec![],
        }
    }
}

/// Git sync of `vault/journal` with a remote shared with the phone app.
/// The remote itself lives in the journal repository (`sb sync init <url>`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncConfig {
    /// Pause syncing without removing the repository.
    pub enabled: bool,
    /// Name of this device in commit messages.
    pub device: String,
    pub branch: String,
    /// The daemon also syncs after every journal change.
    pub interval_minutes: u64,
}

impl Default for SyncConfig {
    fn default() -> Self {
        SyncConfig { enabled: true, device: "pc".into(), branch: "main".into(), interval_minutes: 5 }
    }
}

/// One connected account, e.g. `id = "perso"`, `kind = "google"`, `services = ["mail"]`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AccountConfig {
    /// Short name used in commands and storage (letters, digits, `-`, `_`).
    pub id: String,
    /// Provider: `google`, `slack` (mail service only, read with a user token) or
    /// `linkedin` (network service only: the member's own data, read only).
    pub kind: String,
    /// What to use from it: `mail` (read only), `calendar` (busy times), `drafts` (with
    /// `mail`: reply drafts created in Gmail, never sent), `network` (LinkedIn: read
    /// your own data through the data portability API).
    pub services: Vec<String>,
    /// Free description shown in listings.
    pub label: String,
    /// Slack only: conversations to read (names without `#`; a DM by the person's
    /// name). Empty: every conversation the user is in.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub channels: Vec<String>,
    /// Slack only: conversations never read.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ignore_channels: Vec<String>,
}

impl Default for AccountConfig {
    fn default() -> Self {
        AccountConfig {
            id: String::new(),
            kind: "google".into(),
            services: vec!["mail".into()],
            label: String::new(),
            channels: vec![],
            ignore_channels: vec![],
        }
    }
}

/// Mail reading (`sb mail …`). Bodies are never stored, only metadata and a summary.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MailConfig {
    pub enabled: bool,
    /// How far back the first sync of an account reads; afterwards only new mail.
    pub bootstrap_days: i64,
    /// Sender domains or addresses ignored completely: never stored, summarized nor sent to the model.
    #[serde(alias = "exclude")]
    pub ignore: Vec<String>,
    /// Subject fragments (case and accents ignored) of mail ignored completely.
    pub ignore_subjects: Vec<String>,
    /// Sender domains or addresses kept as metadata only (never sent to the model).
    pub sensitive: Vec<String>,
    /// Gmail categories stored as metadata only (newsletters, social networks…).
    pub skip_categories: Vec<String>,
    /// Characters of each body sent to the model (quoted replies removed first).
    pub body_chars: usize,
    /// Model calls per processing pass; the rest waits for the next pass.
    pub max_calls_per_pass: u32,
    /// Daemon: minutes between two syncs (no model call).
    pub sync_minutes: u64,
    /// Sender domain or address -> project, e.g. `"example.edu" = "School"`.
    pub projects: BTreeMap<String, String>,
    /// Categories the model may use (`[[mail.categories]]`), besides the built-in ones.
    pub categories: Vec<MailCategory>,
    /// Deterministic rules (`[[mail.rules]]`): matched before any model call.
    pub rules: Vec<MailRule>,
    /// Watched senders (`[[mail.watch]]`): every incoming mail raises an alert.
    pub watch: Vec<MailWatch>,
    /// Suggestions whose title or project contains one of these (case and accents
    /// ignored) are dropped: topics that are not yours.
    pub skip_suggestions: Vec<String>,
    /// Undated suggestions older than this many days are dropped from the queue.
    pub suggestion_days: i64,
    /// Added at the end of every reply draft (accounts with the `drafts` service).
    pub signature: String,
    /// Categories for which no reply draft is written.
    pub drafts_skip_categories: Vec<String>,
    /// Project of a task -> account that holds its mail drafts (e.g. a club's mailbox).
    /// Without an entry, and with several draft accounts, a new mail waits for an account.
    pub draft_accounts: BTreeMap<String, String>,
}

/// Built-in categories: low-importance bulk mail, and anything else.
pub const MAIL_NEWSLETTER: &str = "newsletter";
pub const MAIL_OTHER: &str = "other";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct MailCategory {
    /// Short id (letters, digits, `-`, `_`), e.g. "school-courses".
    pub id: String,
    /// What belongs here, in plain words (sent to the model).
    pub description: String,
    /// Private matters: one generic summary line, no detail, no suggestion text.
    pub minimal: bool,
    /// Tasks may be suggested from this mail (false: summaries only, e.g. mass mailing lists).
    pub suggest: bool,
}

impl Default for MailCategory {
    fn default() -> Self {
        MailCategory { id: String::new(), description: String::new(), minimal: false, suggest: true }
    }
}

/// A deterministic rule: any listed criterion that matches gives the category.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct MailRule {
    pub category: String,
    /// Sender domains or addresses.
    pub from: Vec<String>,
    /// Recipient (To/Cc) domains or addresses.
    pub to: Vec<String>,
    /// Domains or addresses in `Delivered-To` / `X-Original-To` (mail forwarded from another box).
    pub delivered_to: Vec<String>,
    /// Subject starts (case ignored, after "Re:"/"Fwd:"), e.g. "[news]".
    pub subject_prefix: Vec<String>,
    /// Fragments of the `List-Id` header.
    pub list_id: Vec<String>,
    /// "low": stored as unimportant, never sent to the model.
    pub importance: String,
}

/// Watched senders, e.g. an employer: alert in the briefing, never silently dropped.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct MailWatch {
    /// Short id, also used as the category of these mails.
    pub name: String,
    /// Sender domains or addresses.
    pub from: Vec<String>,
    /// Sender or subject fragments that are NOT alerts (e.g. a works council): low importance.
    pub except: Vec<String>,
    /// "local": alert with sender, subject and date only, nothing sent to the model.
    /// "model": the model writes the summary, expected action and due date.
    pub summary_mode: String,
}

impl Default for MailWatch {
    fn default() -> Self {
        MailWatch { name: String::new(), from: vec![], except: vec![], summary_mode: "local".into() }
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 32 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

impl MailConfig {
    /// Every category id usable on a mail.
    pub fn category_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.categories.iter().map(|c| c.id.clone()).collect();
        ids.extend(self.watch.iter().map(|w| w.name.clone()));
        ids.extend([MAIL_NEWSLETTER.to_string(), MAIL_OTHER.to_string()]);
        ids
    }

    pub fn is_minimal(&self, category: &str) -> bool {
        self.categories.iter().any(|c| c.id == category && c.minimal)
    }

    /// Tasks may be suggested from mail of this category (never from newsletters).
    pub fn suggests(&self, category: &str) -> bool {
        category != MAIL_NEWSLETTER && !self.categories.iter().any(|c| c.id == category && !c.suggest)
    }

    pub fn validate(&self) -> Result<()> {
        if self.bootstrap_days < 1 {
            bail!("mail.bootstrap_days must be at least 1");
        }
        let mut seen = std::collections::HashSet::new();
        for id in self.categories.iter().map(|c| &c.id).chain(self.watch.iter().map(|w| &w.name)) {
            if !valid_id(id) {
                bail!("mail category/watch id '{id}' must be 1-32 letters, digits, '-' or '_'");
            }
            if id == MAIL_NEWSLETTER || id == MAIL_OTHER || !seen.insert(id.clone()) {
                bail!("mail category '{id}' is defined twice (or is built in)");
            }
        }
        let ids = self.category_ids();
        for r in &self.rules {
            if !ids.contains(&r.category) {
                bail!("mail rule: unknown category '{}' (define it in [[mail.categories]])", r.category);
            }
            if !["", "low", "normal"].contains(&r.importance.as_str()) {
                bail!("mail rule importance must be \"low\" or \"normal\"");
            }
            if r.from.is_empty()
                && r.to.is_empty()
                && r.delivered_to.is_empty()
                && r.subject_prefix.is_empty()
                && r.list_id.is_empty()
            {
                bail!("mail rule for '{}' has no criterion", r.category);
            }
        }
        for w in &self.watch {
            if !["local", "model"].contains(&w.summary_mode.as_str()) {
                bail!("mail.watch '{}': summary_mode must be \"local\" or \"model\"", w.name);
            }
            if w.from.is_empty() {
                bail!("mail.watch '{}' needs at least one sender in `from`", w.name);
            }
        }
        Ok(())
    }
}

/// Follow-ups: short messages to keep in touch with people of your network, chosen
/// by rules (no model) and written at the evening pass. Never sent by the app.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LinkedinConfig {
    /// Follow-ups proposed per rolling week (0: none). At most one per evening.
    pub followups_per_week: usize,
    /// A person you exchanged with and have not since this many months is proposed.
    pub silence_months: i64,
    /// A person proposed (sent or dropped) is not proposed again before this many days.
    pub cooldown_days: i64,
}

impl Default for LinkedinConfig {
    fn default() -> Self {
        LinkedinConfig { followups_per_week: 3, silence_months: 4, cooldown_days: 90 }
    }
}

impl Default for MailConfig {
    fn default() -> Self {
        MailConfig {
            enabled: true,
            bootstrap_days: 60,
            ignore: vec![],
            ignore_subjects: vec![],
            sensitive: vec![],
            skip_categories: vec!["CATEGORY_PROMOTIONS".into(), "CATEGORY_SOCIAL".into(), "CATEGORY_FORUMS".into()],
            body_chars: 1500,
            max_calls_per_pass: 6,
            sync_minutes: 30,
            projects: BTreeMap::new(),
            categories: vec![],
            rules: vec![],
            watch: vec![],
            skip_suggestions: vec![],
            suggestion_days: 21,
            signature: String::new(),
            drafts_skip_categories: vec![],
            draft_accounts: BTreeMap::new(),
        }
    }
}

/// One calendar of a connected account (`[[calendars]]`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CalendarSource {
    /// Id of an `[[accounts]]` entry that uses the `calendar` service.
    pub account: String,
    /// Calendar name as shown in Google Calendar (`primary` = the account's main one).
    pub name: String,
    /// Free label used by the planner and the model: course, exam, sport, work, other…
    pub kind: String,
    /// Keep event titles locally (false: busy time only, read through free/busy).
    pub titles: bool,
    /// The app may create, move and cancel events here (needs `calendar.events`).
    pub edit: bool,
}

impl Default for CalendarSource {
    fn default() -> Self {
        CalendarSource { account: String::new(), name: String::new(), kind: "other".into(), titles: true, edit: false }
    }
}

/// A recurring block (`[[routines]]`): `per_day` or `per_week` sessions of `minutes`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RoutineConfig {
    pub name: String,
    /// Sessions each day (0: weekly routine).
    pub per_day: u32,
    /// Sessions each week, Monday to Sunday (0: daily routine).
    pub per_week: u32,
    pub minutes: i64,
    /// When it may be placed, `[schedule]` window syntax; empty: the work hours.
    pub hours: Vec<String>,
    /// Days left free between two sessions of a weekly routine.
    pub rest_days: i64,
    /// Travel time each way, booked before and after each session (in the same block).
    pub travel_minutes: i64,
    /// Calendar of the blocks, "account/name" from [[calendars]] with edit = true
    /// (empty: the Second Brain calendar).
    pub calendar: String,
}

impl Default for RoutineConfig {
    fn default() -> Self {
        RoutineConfig {
            name: String::new(),
            per_day: 0,
            per_week: 0,
            minutes: 30,
            hours: vec![],
            rest_days: 0,
            travel_minutes: 0,
            calendar: String::new(),
        }
    }
}

impl RoutineConfig {
    pub fn validate(&self) -> Result<()> {
        let n = &self.name;
        if n.trim().is_empty() || n.chars().count() > 40 {
            bail!("routines: a name of 1-40 characters is needed");
        }
        if (self.per_day == 0) == (self.per_week == 0) {
            bail!("routine '{n}': set either per_day or per_week");
        }
        if self.per_day > 3 || self.per_week > 14 {
            bail!("routine '{n}': at most 3 per day or 14 per week");
        }
        if !(10..=240).contains(&self.minutes) {
            bail!("routine '{n}': minutes must be between 10 and 240");
        }
        if !(0..=3).contains(&self.rest_days) {
            bail!("routine '{n}': rest_days must be between 0 and 3");
        }
        if !(0..=120).contains(&self.travel_minutes) {
            bail!("routine '{n}': travel_minutes must be between 0 and 120");
        }
        for h in &self.hours {
            parse_window(h).with_context(|| format!("routine '{n}'"))?;
        }
        Ok(())
    }

    /// Placement windows (None: use the work hours).
    pub fn windows(&self) -> Option<Vec<Window>> {
        (!self.hours.is_empty()).then(|| self.hours.iter().filter_map(|s| parse_window(s).ok()).flatten().collect())
    }
}

pub const KIND_SLACK: &str = "slack";
pub const KIND_LINKEDIN: &str = "linkedin";
pub const ACCOUNT_KINDS: &[&str] = &["google", KIND_SLACK, KIND_LINKEDIN];
pub const GOOGLE_SERVICES: &[&str] = &["mail", "calendar", "drafts"];
pub const SERVICE_NETWORK: &str = "network";

impl AccountConfig {
    pub fn validate(&self) -> Result<()> {
        let ok = !self.id.is_empty()
            && self.id.len() <= 32
            && self.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !ok {
            bail!("account id '{}' must be 1-32 letters, digits, '-' or '_'", self.id);
        }
        if !ACCOUNT_KINDS.contains(&self.kind.as_str()) {
            bail!("account '{}': unknown kind '{}' (supported: {})", self.id, self.kind, ACCOUNT_KINDS.join(", "));
        }
        if self.kind == KIND_SLACK && self.services.iter().any(|s| s != "mail") {
            bail!("account '{}': a slack account only supports services = [\"mail\"]", self.id);
        }
        if self.kind != KIND_SLACK && !(self.channels.is_empty() && self.ignore_channels.is_empty()) {
            bail!("account '{}': channels and ignore_channels are for slack accounts", self.id);
        }
        if self.kind == KIND_LINKEDIN {
            if self.services != [SERVICE_NETWORK] {
                bail!("account '{}': a linkedin account only supports services = [\"{SERVICE_NETWORK}\"]", self.id);
            }
            return Ok(());
        }
        for s in &self.services {
            if !GOOGLE_SERVICES.contains(&s.as_str()) {
                bail!("account '{}': unknown service '{s}' (supported: {})", self.id, GOOGLE_SERVICES.join(", "));
            }
        }
        if self.uses("drafts") && !self.uses("mail") {
            bail!("account '{}': the drafts service needs \"mail\" in services too", self.id);
        }
        Ok(())
    }

    pub fn uses(&self, service: &str) -> bool {
        self.services.iter().any(|s| s == service)
    }
}

impl Config {
    pub fn load(path: &Path) -> Result<Config> {
        if !path.exists() {
            return Ok(Config::default());
        }
        let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let cfg: Config = toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&self) -> Result<()> {
        self.tz()?;
        for s in
            self.schedule.work_hours.iter().chain(&self.schedule.protected).chain(&self.schedule.session_prefix_hours)
        {
            parse_window(s)?;
        }
        if self.schedule.session_prefix.chars().count() > 20 {
            bail!("schedule.session_prefix: at most 20 characters");
        }
        parse_hhmm(&self.autonomy.briefing_time)?;
        parse_hhmm(&self.autonomy.synthesis_time)?;
        parse_hhmm(&self.autonomy.maintenance_time)?;
        parse_hhmm(&self.autonomy.evening_time)?;
        if !["dry-run", "auto"].contains(&self.autonomy.calendar_writes.as_str()) {
            bail!("autonomy.calendar_writes must be 'dry-run' or 'auto'");
        }
        let s = &self.schedule;
        if s.min_block_minutes <= 0 || s.max_block_minutes < s.min_block_minutes {
            bail!("schedule: need 0 < min_block_minutes <= max_block_minutes");
        }
        if !(0..=6000).contains(&s.exam_revision_minutes) || !(1..=90).contains(&s.exam_revision_days) {
            bail!("schedule: exam_revision_minutes 0-6000, exam_revision_days 1-90");
        }
        let mut ids = std::collections::HashSet::new();
        for a in &self.accounts {
            a.validate()?;
            if !ids.insert(a.id.as_str()) {
                bail!("account '{}' is listed twice", a.id);
            }
        }
        self.mail.validate()?;
        let mut seen = std::collections::HashSet::new();
        for c in &self.calendars {
            let name = format!("{}/{}", c.account, c.name);
            if c.name.trim().is_empty() {
                bail!("calendars: an entry of account '{}' has no name", c.account);
            }
            if !self.account(&c.account).is_some_and(|a| a.uses("calendar")) {
                bail!("calendar '{name}': account '{}' must exist and list \"calendar\" in its services", c.account);
            }
            if c.edit && !c.titles {
                bail!("calendar '{name}': edit = true needs titles = true");
            }
            if !seen.insert(name.clone()) {
                bail!("calendar '{name}' is listed twice");
            }
        }
        let writable = |what: &str, r: &str| -> Result<()> {
            if r.is_empty() || self.calendar_ref(r).is_some_and(|c| c.edit) {
                return Ok(());
            }
            bail!("{what}: '{r}' must be account/name of a [[calendars]] entry with edit = true")
        };
        writable("schedule.sessions_calendar", &self.schedule.sessions_calendar)?;
        for (p, r) in &self.schedule.session_calendars {
            writable(&format!("schedule.session_calendars.{p}"), r)?;
        }
        let mut names = std::collections::HashSet::new();
        for r in &self.routines {
            writable(&format!("routine '{}'", r.name), &r.calendar)?;
            r.validate()?;
            if !names.insert(r.name.as_str()) {
                bail!("routine '{}' is listed twice", r.name);
            }
        }
        crate::types::check_schema(&self.types)?;
        Ok(())
    }

    /// The [[calendars]] entry named "account/name" (calendar name without case or accents).
    pub fn calendar_ref(&self, r: &str) -> Option<&CalendarSource> {
        let (a, n) = r.split_once('/')?;
        let fold = |s: &str| crate::util::fold(s.trim());
        self.calendars.iter().find(|c| c.account == a.trim() && fold(&c.name) == fold(n))
    }

    pub fn routine(&self, name: &str) -> Option<&RoutineConfig> {
        self.routines.iter().find(|r| r.name == name)
    }

    /// Calendars configured for one account.
    pub fn calendars_of(&self, account: &str) -> impl Iterator<Item = &CalendarSource> {
        self.calendars.iter().filter(move |c| c.account == account)
    }

    pub fn account(&self, id: &str) -> Option<&AccountConfig> {
        self.accounts.iter().find(|a| a.id == id)
    }

    pub fn tz(&self) -> Result<chrono_tz::Tz> {
        self.timezone.parse().map_err(|_| anyhow::anyhow!("unknown timezone '{}'", self.timezone))
    }

    pub fn windows(&self, protected: bool) -> Vec<Window> {
        let src = if protected { &self.schedule.protected } else { &self.schedule.work_hours };
        src.iter().filter_map(|s| parse_window(s).ok()).flatten().collect()
    }
}

/// A weekly recurring time window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    pub day: Weekday,
    pub start: NaiveTime,
    pub end: NaiveTime,
}

pub fn parse_hhmm(s: &str) -> Result<NaiveTime> {
    let s = s.trim();
    if s == "24:00" {
        return Ok(NaiveTime::from_hms_opt(23, 59, 59).unwrap());
    }
    NaiveTime::parse_from_str(s, "%H:%M").with_context(|| format!("bad time '{s}' (want HH:MM)"))
}

fn parse_day(s: &str) -> Result<Weekday> {
    Ok(match &s.to_ascii_lowercase()[..] {
        "mon" => Weekday::Mon,
        "tue" => Weekday::Tue,
        "wed" => Weekday::Wed,
        "thu" => Weekday::Thu,
        "fri" => Weekday::Fri,
        "sat" => Weekday::Sat,
        "sun" => Weekday::Sun,
        _ => bail!("bad weekday '{s}' (use mon..sun)"),
    })
}

/// Parse `"mon-fri 09:00-12:30"`, `"sat 10:00-12:00"`, `"daily 22:00-24:00"`
/// or `"mon,wed 18:00-20:00"` into one window per day.
pub fn parse_window(s: &str) -> Result<Vec<Window>> {
    let (days, times) = s.trim().split_once(' ').with_context(|| format!("bad window '{s}'"))?;
    let (a, b) = times.trim().split_once('-').with_context(|| format!("bad window times '{s}'"))?;
    let (start, end) = (parse_hhmm(a)?, parse_hhmm(b)?);
    if end <= start {
        bail!("window '{s}' ends before it starts");
    }
    let mut out_days = vec![];
    for part in days.split(',') {
        let part = part.trim();
        if part == "daily" {
            out_days.extend([
                Weekday::Mon,
                Weekday::Tue,
                Weekday::Wed,
                Weekday::Thu,
                Weekday::Fri,
                Weekday::Sat,
                Weekday::Sun,
            ]);
        } else if let Some((x, y)) = part.split_once('-') {
            let (mut d, end_d) = (parse_day(x)?, parse_day(y)?);
            loop {
                out_days.push(d);
                if d == end_d {
                    break;
                }
                d = d.succ();
            }
        } else {
            out_days.push(parse_day(part)?);
        }
    }
    Ok(out_days.into_iter().map(|day| Window { day, start, end }).collect())
}

pub const DEFAULT_CONFIG: &str = r#"# Second Brain configuration. All keys are optional.
# IANA timezone (`sb init` writes the system one here).
timezone = "UTC"
# Language of generated notes, themes and syntheses (proper nouns/tech terms stay as written): "en", "fr", …
language = "en"
# Language of the interface (sb dash, graph and syntheses pages): "en" or "fr" (key L in sb dash).
ui_language = "en"
# Tasks written without +project go to this project, e.g. "inbox" ("" = none).
default_project = ""

[provider]
# claude | codex | anthropic-api | none
kind = "claude"
model = "haiku"
# Writing (morning note, evening synthesis, reply drafts, syntheses); empty: model above.
# model_write = "sonnet"
timeout_secs = 120
max_retries = 1

[budget]
max_calls_per_day = 40
max_input_tokens_per_day = 400000
# A whole day's note is read in one call so the model sees full context.
max_batch_tokens = 12000
# `sb ask` sends every journal block while they fit in this many tokens; beyond,
# it sends the best search results within memory_tokens (measured: bench/README.md).
whole_memory_tokens = 16000
memory_tokens = 16000

[ingest]
llm_extraction = true
# After new items appear, a reflection pass links them to everything else (up to 6 calls).
auto_connect = false
min_block_words = 1
# On a large brain, one extra call per note picks the themes the model sees.
route_themes = false

[reflection]
# Model passes during maintenance (sb consolidate, daemon). Off until measured.
summaries = false
connect = false

[taxonomy]
# Place every item in a grand theme › theme tree (costs output tokens).
enabled = false
# How the model organises your knowledge: grand themes › themes › items.
# These are examples it reuses and extends, not a closed list: describe your own world.
areas = ["Work", "Learning", "Technology", "Health", "Finance", "Relationships", "Creativity"]
themes = ["Team meetings", "Reading notes", "Home lab", "Running", "Budgeting"]
# Optional context about you, e.g. "Nurse working night shifts, learning Spanish."
about = ""
# Optional extra extraction rules, one sentence each.
rules = []

[schedule]
work_hours = ["mon-fri 09:00-12:30", "mon-fri 14:00-18:00", "sat 10:00-12:00"]
protected = ["sun 00:00-24:00", "daily 20:00-24:00"]
max_focus_minutes_per_day = 300
min_block_minutes = 30
max_block_minutes = 90
break_minutes = 10
horizon_days = 14
default_estimate_minutes = 60
# Only tasks with a due date get work sessions in the calendar.
plan_undated = false
# true: tasks that are only a message to send ("Envoyer à…", "Répondre à…") get a draft, no session.
skip_message_tasks = false
# Revision before each exam of a calendar with kind = "exam" (0: off): a task due the day before.
exam_revision_minutes = 0
exam_revision_days = 21
# Calendar of work sessions: "account/name" of a [[calendars]] entry with edit = true
# (empty: Second Brain), and per project.
sessions_calendar = ""
# session_calendars = { "Side project" = "work/Projects" }
# Title prefix of work sessions within these hours (e.g. the place you work at).
session_prefix = ""
session_prefix_hours = []
# Work sessions as all-day events (free), the planned time at the start of the title.
sessions_all_day = false

[calendar]
# Connect with `sb calendar auth` (guided). Set to false to pause calendar use.
enabled = true
agent_calendar_name = "Second Brain"
busy_calendars = ["primary"]
# Two-way Google Tasks sync: one list per project + this default list.
tasks_sync = true
tasks_list_name = "Second Brain"

[autonomy]
# dry-run: plans are only proposed. auto: applied to the agent calendar.
calendar_writes = "dry-run"
briefing_time = "07:00"
# Daily synthesis (weekly on Sundays, monthly on the last day of the month).
synthesis_time = "21:30"
maintenance_time = "03:00"
# Evening routine: bloc-notes (new text only), the day's batch with the model
# (journal + mail), then the evening recap in vault/summaries/evening/.
evening_time = "20:00"
# With daemon_llm = false, still allow that one batched pass in the evening.
evening_llm = true
calendar_sync_minutes = 15
# false: the daemon makes no model call (sync and explicit syntax only; `sb ingest` does the rest).
daemon_llm = true
notify_command = []

# Your own item types, beyond tasks, knowledge, ideas, resources… The model fills
# their fields from free text; Rust checks every value. Field types: text, number,
# date, url, list, choice (with `choices`), bool. Example:
#
# [[types]]
# name = "recipe"
# describe = "A dish to cook or that was cooked."
# prefix = "Recipe:"        # optional, no model call: Recipe: Carbonara | time: 30
# fields = [
#   { name = "ingredients", type = "list" },
#   { name = "time", type = "number", describe = "minutes" },
#   { name = "status", type = "choice", choices = ["to try", "cooked"] },
# ]

[sync]
# Journal sync with the phone app: set up once with `sb sync init <git url>`.
enabled = true
device = "pc"
interval_minutes = 5

[mail]
# Read-only mail. Only metadata and a short summary are stored, never the body.
enabled = true
# First sync of an account reads this many days back, then only new mail.
bootstrap_days = 60
# Ignored completely (never stored): sender domains or addresses, and subject fragments.
ignore = []
ignore_subjects = []
# Sender domains or addresses kept as metadata only, never sent to the model.
sensitive = []
max_calls_per_pass = 6
# Task suggestions dropped when their title or project contains one of these
# (topics that are not yours); undated suggestions leave the queue after this many days.
skip_suggestions = []
suggestion_days = 21
# Reply drafts (accounts with "drafts" in services): signature added at the end, and
# categories for which no draft is written. Drafts are created in Gmail, never sent.
signature = ""
drafts_skip_categories = []
# Project of a task -> account of its mail drafts, e.g. { "club" = "club-mailbox" }.
draft_accounts = {}

# Sender domain or address -> project.
[mail.projects]
# "example.edu" = "School"

# Categories the model may choose (besides "newsletter" and "other"):
# [[mail.categories]]
# id = "school"
# description = "school news, campus, events"
# minimal = false          # true: generic one-line summary only (health, family)
# suggest = true           # false: summaries only, no task suggested (mass mailing lists)

# Deterministic rules, checked before any model call (any criterion matches):
# [[mail.rules]]
# category = "school"
# delivered_to = ["example.edu"]
# subject_prefix = ["[news]"]
# importance = "low"       # optional: unimportant, never sent to the model

# Watched senders: every incoming mail raises an alert in the briefing.
# [[mail.watch]]
# name = "employer"
# from = ["example.com"]
# except = ["[works council]"]
# summary_mode = "local"   # "model": summary + expected action by the model

# Connected accounts: add one with `sb account add <id>`, connect it with `sb account auth <id>`.
# [[accounts]]
# id = "perso"
# kind = "google"
# services = ["mail"]      # add "drafts" for reply drafts in Gmail (never sent)

# Calendars of these accounts (the account needs "calendar" in its services).
# Every listed calendar counts as busy time for the planner.
# [[calendars]]
# account = "perso"
# name = "Courses"       # as shown in Google Calendar; "primary" = the main one
# kind = "course"        # course, exam, sport, work, other…
# titles = true          # false: busy time only (free/busy, no title ever read)
# edit = false           # true: the app may create, move and cancel events here

# Routines: placed by `sb plan` before tasks, in the Second Brain calendar.
# [[routines]]
# name = "Sport"
# per_week = 3
# minutes = 90
# rest_days = 1          # a free day between two sessions
# travel_minutes = 40    # each way, booked around the session
# hours = ["daily 10:00-21:00"]
# calendar = "perso/Sport" # a [[calendars]] entry with edit = true (default: Second Brain)
#
# [[routines]]
# name = "Language"
# per_day = 1
# minutes = 30
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_windows() {
        let w = parse_window("mon-fri 09:00-12:30").unwrap();
        assert_eq!(w.len(), 5);
        assert_eq!(w[4].day, Weekday::Fri);
        assert_eq!(parse_window("daily 20:00-24:00").unwrap().len(), 7);
        assert_eq!(parse_window("sat,sun 10:00-11:00").unwrap().len(), 2);
        assert!(parse_window("mon 12:00-10:00").is_err());
    }

    #[test]
    fn types_are_read_and_checked() {
        let c: Config = toml::from_str(
            r#"
            [[types]]
            name = "book"
            fields = [{ name = "author" }, { name = "rating", type = "number", min = 1, max = 5 }]
            "#,
        )
        .unwrap();
        assert_eq!(c.types[0].plural(), "Books");
        assert!(c.validate().is_ok());
        let bad: Config = toml::from_str("[[types]]\nname = \"task\"\n").unwrap();
        assert!(bad.validate().is_err());
    }

    #[test]
    fn default_config_parses() {
        let c: Config = toml::from_str(DEFAULT_CONFIG).unwrap();
        c.validate().unwrap();
        assert_eq!(c.windows(true).len(), 8);
        assert_eq!(c.mail.bootstrap_days, 60);
    }

    #[test]
    fn parses_and_checks_accounts() {
        let c: Config = toml::from_str(
            "[[accounts]]\nid = \"perso\"\nservices = [\"mail\", \"calendar\"]\n\n[[accounts]]\nid = \"work\"\n",
        )
        .unwrap();
        c.validate().unwrap();
        assert_eq!(c.accounts.len(), 2);
        assert!(c.account("perso").unwrap().uses("calendar"));
        assert_eq!(c.account("work").unwrap().kind, "google");
        let bad: Config = toml::from_str("[[accounts]]\nid = \"a b\"\n").unwrap();
        assert!(bad.validate().is_err());
        let twice: Config = toml::from_str("[[accounts]]\nid = \"a\"\n[[accounts]]\nid = \"a\"\n").unwrap();
        assert!(twice.validate().is_err());
        let svc: Config = toml::from_str("[[accounts]]\nid = \"a\"\nservices = [\"fax\"]\n").unwrap();
        assert!(svc.validate().is_err());
    }

    #[test]
    fn linkedin_accounts_use_the_network_service_only() {
        let parse = |services: &str| {
            toml::from_str::<Config>(&format!(
                "[[accounts]]\nid = \"li\"\nkind = \"linkedin\"\nservices = {services}\n"
            ))
            .unwrap()
            .validate()
        };
        parse("[\"network\"]").unwrap();
        assert!(parse("[\"mail\"]").is_err());
        assert!(parse("[\"network\", \"drafts\"]").is_err());
        let google: Config = toml::from_str("[[accounts]]\nid = \"g\"\nservices = [\"network\"]\n").unwrap();
        assert!(google.validate().is_err(), "network is for linkedin accounts");
    }

    #[test]
    fn checks_calendars() {
        let base = "[[accounts]]\nid = \"p\"\nservices = [\"mail\", \"calendar\"]\n[[accounts]]\nid = \"m\"\n";
        let parse = |extra: &str| toml::from_str::<Config>(&format!("{base}{extra}")).unwrap().validate();
        let ok = toml::from_str::<Config>(&format!(
            "{base}[[calendars]]\naccount = \"p\"\nname = \"Courses\"\nkind = \"course\"\nedit = true\n"
        ))
        .unwrap();
        ok.validate().unwrap();
        assert!(ok.calendars[0].titles);
        assert_eq!(ok.calendars_of("p").count(), 1);
        // The account must use the calendar service.
        assert!(parse("[[calendars]]\naccount = \"m\"\nname = \"X\"\n").is_err());
        assert!(parse("[[calendars]]\naccount = \"zz\"\nname = \"X\"\n").is_err());
        assert!(parse("[[calendars]]\naccount = \"p\"\nname = \"X\"\ntitles = false\nedit = true\n").is_err());
        assert!(parse("[[calendars]]\naccount = \"p\"\nname = \" \"\n").is_err());
        let twice = "[[calendars]]\naccount = \"p\"\nname = \"X\"\n";
        assert!(parse(&format!("{twice}{twice}")).is_err());
    }

    #[test]
    fn checks_routines() {
        let parse = |t: &str| toml::from_str::<Config>(t).unwrap().validate();
        parse("[[routines]]\nname = \"Sport\"\nper_week = 3\nminutes = 90\nrest_days = 1\nhours = [\"daily 10:00-21:00\"]\n")
            .unwrap();
        let c: Config = toml::from_str("[[routines]]\nname = \"L\"\nper_day = 1\n").unwrap();
        assert_eq!(c.routine("L").unwrap().minutes, 30);
        assert!(c.routine("L").unwrap().windows().is_none());
        assert!(parse("[[routines]]\nname = \"x\"\n").is_err());
        assert!(parse("[[routines]]\nname = \"x\"\nper_day = 1\nper_week = 2\n").is_err());
        assert!(parse("[[routines]]\nname = \"x\"\nper_day = 1\nminutes = 5\n").is_err());
        assert!(parse("[[routines]]\nname = \"x\"\nper_day = 1\nhours = [\"someday\"]\n").is_err());
        assert!(parse("[[routines]]\nname = \"x\"\nper_day = 1\n[[routines]]\nname = \"x\"\nper_week = 1\n").is_err());
    }

    #[test]
    fn checks_mail_categories_rules_and_watch() {
        let ok: Config = toml::from_str(
            r#"
[mail]
exclude = ["old.example"]
[[mail.categories]]
id = "school"
description = "school"
[[mail.rules]]
category = "school"
subject_prefix = ["[news]"]
[[mail.watch]]
name = "employer"
from = ["corp.example"]
"#,
        )
        .unwrap();
        ok.validate().unwrap();
        assert_eq!(ok.mail.ignore, vec!["old.example"], "old key still read");
        assert_eq!(ok.mail.watch[0].summary_mode, "local", "safe default");
        assert!(ok.mail.category_ids().contains(&"employer".to_string()));
        let bad = |t: &str| toml::from_str::<Config>(t).unwrap().validate().is_err();
        assert!(bad("[[mail.rules]]\ncategory = \"nope\"\nfrom = [\"x.org\"]\n"));
        assert!(bad("[[mail.rules]]\ncategory = \"other\"\n"));
        assert!(bad("[[mail.watch]]\nname = \"w\"\nfrom = [\"x.org\"]\nsummary_mode = \"cloud\"\n"));
        assert!(bad("[[mail.categories]]\nid = \"newsletter\"\n"));
    }
}
