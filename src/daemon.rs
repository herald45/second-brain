//! Event-driven background process. One thread, blocking on filesystem events
//! with a timeout; timers are checked on wake-up and persisted in SQLite so a
//! restart neither repeats nor skips daily jobs. The model is only invoked by
//! ingestion of *changed* journal blocks (and optional consolidation), and never
//! when `autonomy.daemon_llm = false`. Mail is fetched every `mail.sync_minutes`
//! without the model; `sb ingest` reads it.

use crate::brain::Brain;
use crate::config::parse_hhmm;
use crate::db::{kv_get, kv_set};
use crate::util::{parse_ts, sha256_hex, ts};
use crate::{briefing, calendar, consolidate, ingest, planner, sync};
use anyhow::{Result, bail};
use chrono::{Datelike, Duration};
use notify::{RecursiveMode, Watcher};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Instant;

/// What changed, so only the relevant downstream workflows run.
#[derive(Debug, Default)]
pub struct Outcome {
    pub replan: bool,
    pub messages: Vec<String>,
}

/// Plan workflow honouring the autonomy policy.
pub fn replan(brain: &Brain, be: Option<&calendar::Backend>) -> Result<Vec<String>> {
    // Revision tasks for coming exams: created in auto mode, else shown with the plan proposal.
    let needs = crate::agendas::revise::needs(brain)?;
    if brain.cfg.autonomy.calendar_writes == "auto" && !needs.is_empty() {
        crate::agendas::revise::apply(brain, &needs)?;
    }
    let diff = planner::compute(brain)?;
    if diff.is_empty() {
        return Ok(vec![]);
    }
    if brain.cfg.autonomy.calendar_writes == "auto" {
        let created = planner::apply(brain, &diff, "system")?;
        let mut msgs = vec![format!("Plan updated: {} new session(s), {} cancelled", created.len(), diff.cancel.len())];
        if let Some(be) = be {
            match calendar::sync(brain, be, true) {
                Ok(r) => msgs.push(format!("Calendar: {} created, {} removed", r.pushed, r.removed)),
                Err(e) => msgs.push(format!("Calendar push failed, will retry: {e:#}")),
            }
        }
        if !crate::agendas::agenda_accounts(brain).is_empty() {
            let r = crate::agendas::connect_all(brain).and_then(|apis| {
                crate::agendas::push::push(brain, &|id| apis.get(id).map(|a| a as &dyn crate::agendas::AgendaApi))
            });
            match r {
                Ok(r) if r.created + r.removed + r.renamed > 0 => {
                    msgs.push(format!("Your calendars: {} created, {} removed", r.created, r.removed))
                }
                Ok(r) if !r.errors.is_empty() => msgs.push(format!("Your calendars: {}", r.errors.join("; "))),
                Ok(_) => {}
                Err(e) => msgs.push(format!("Your calendars not updated, will retry: {e:#}")),
            }
        }
        Ok(msgs)
    } else {
        // Dry-run policy: propose once per distinct plan.
        let text = planner::diff_text(brain, &diff);
        let fp = sha256_hex(&text);
        if kv_get(&brain.conn, "proposed_plan_fp")?.as_deref() == Some(fp.as_str()) {
            return Ok(vec![]);
        }
        kv_set(&brain.conn, "proposed_plan_fp", &fp)?;
        Ok(vec![format!(
            "Plan proposal ({} new, {} cancelled) - review `sb plan`, apply `sb plan --apply`",
            diff.create.len(),
            diff.cancel.len()
        )])
    }
}

/// Keep Google in step with the brain: two-way Google Tasks sync, then (after a
/// local change, in `auto` mode) re-plan and push work sessions to the calendar.
pub fn sync_google(brain: &Brain, be: &calendar::Backend, changed: bool) -> Result<Vec<String>> {
    let mut msgs = vec![];
    let mut changed = changed;
    if brain.cfg.calendar.tasks_sync {
        let r = crate::gtasks::sync(brain, be)?;
        if r.changes() > 0 {
            msgs.push(r.summary());
        }
        changed |= r.done_remote + r.reopened_remote + r.edited_remote + r.deleted_remote + r.imported > 0;
    }
    if changed && brain.cfg.autonomy.calendar_writes == "auto" {
        let planned = replan(brain, Some(be))?;
        if planned.is_empty() {
            // Nothing to re-plan, but cancelled sessions may still need removing.
            let r = calendar::sync(brain, be, true)?;
            if r.pushed + r.removed > 0 {
                msgs.push(format!("Calendar: {} created, {} removed", r.pushed, r.removed));
            }
        }
        msgs.extend(planned);
    }
    Ok(msgs)
}

fn lease(brain: &Brain) -> Result<()> {
    let me = std::process::id().to_string();
    if let (Some(hb), Some(pid)) = (kv_get(&brain.conn, "daemon_heartbeat")?, kv_get(&brain.conn, "daemon_pid")?)
        && pid != me
        && parse_ts(&hb).is_ok_and(|t| chrono::Utc::now() - t < Duration::seconds(150))
    {
        bail!("another daemon (pid {pid}) is running; refusing to start a duplicate");
    }
    kv_set(&brain.conn, "daemon_pid", &me)?;
    kv_set(&brain.conn, "daemon_heartbeat", &ts(chrono::Utc::now()))?;
    Ok(())
}

fn due_today(brain: &Brain, key: &str, at: &str) -> Result<bool> {
    let now_local = brain.local(brain.now());
    let today = now_local.date_naive().to_string();
    Ok(now_local.time() >= parse_hhmm(at)? && kv_get(&brain.conn, key)?.as_deref() != Some(today.as_str()))
}

/// Run until SIGINT/SIGTERM (installs the signal handler itself).
pub fn run(brain: &mut Brain) -> Result<()> {
    let _controller = crate::server::controller_lock(&brain.home)?;
    let (tx, rx) = mpsc::channel::<PathBuf>();
    let stop = Arc::new(AtomicBool::new(false));
    {
        // Wake the loop immediately on Ctrl-C/SIGTERM via an empty path.
        let (stop, wake) = (stop.clone(), tx.clone());
        ctrlc::set_handler(move || {
            stop.store(true, Ordering::SeqCst);
            let _ = wake.send(PathBuf::new());
        })?;
    }
    run_loop(brain, stop, tx, rx)
}

/// The daemon's work without its lock and signal handler, so that `sb serve`
/// can run it next to the API. An empty path sent on `tx` wakes the loop
/// (to stop it, set `stop` first).
pub fn run_loop(
    brain: &mut Brain,
    stop: Arc<AtomicBool>,
    tx: mpsc::Sender<PathBuf>,
    rx: mpsc::Receiver<PathBuf>,
) -> Result<()> {
    if !brain.cfg.autonomy.daemon_llm {
        without_model(brain);
    }
    let brain: &Brain = brain;
    lease(brain)?;
    let journal_dir = brain.vault().join("journal");
    let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(ev) = res
            && matches!(ev.kind, notify::EventKind::Create(_) | notify::EventKind::Modify(_))
        {
            for p in ev.paths {
                let _ = tx.send(p);
            }
        }
    });
    let mut watcher = match watcher {
        Ok(w) => Some(w),
        Err(e) => {
            tracing::warn!("file watcher unavailable ({e}); falling back to polling every 30s");
            None
        }
    };
    if let Some(w) = watcher.as_mut()
        && let Err(e) = w.watch(&journal_dir, RecursiveMode::Recursive)
    {
        tracing::warn!("cannot watch {} ({e}); polling instead", journal_dir.display());
        watcher = None;
    }
    let be = calendar::Backend::google(brain).unwrap_or_else(|e| {
        tracing::warn!("calendar disabled: {e:#}");
        None
    });
    tracing::info!("daemon started (pid {}), watching {}", std::process::id(), journal_dir.display());

    // Receive what the phone wrote while we were down, then catch up (+ retry pending blocks).
    let mut out = Outcome::default();
    let sync_on = sync::active(brain);
    {
        let _operation = crate::server::operation_lock(&brain.home)?;
        if sync_on {
            sync_journal(brain, &mut out);
        }
        after_ingest(brain, ingest::ingest_all(brain)?, &mut out);
    }
    let mut last_poll = Instant::now();
    let mut last_hourly = Instant::now() - std::time::Duration::from_secs(3600);
    let mut last_cal = Instant::now() - std::time::Duration::from_secs(86_400);
    let mut last_mail = Instant::now() - std::time::Duration::from_secs(86_400);
    let mut last_agenda = Instant::now() - std::time::Duration::from_secs(86_400);
    let mut last_heartbeat = Instant::now();
    let mut dirty: BTreeSet<PathBuf> = BTreeSet::new();
    let mut last_event = Instant::now();
    let mut last_sync = Instant::now();
    let mut sync_due = false;
    let debounce = std::time::Duration::from_secs(brain.cfg.autonomy.debounce_secs);

    while !stop.load(Ordering::SeqCst) {
        // Sleep until an event arrives or the next timer tick (cheap when idle).
        match rx.recv_timeout(std::time::Duration::from_secs(if dirty.is_empty() { 20 } else { 1 })) {
            Ok(p) if p.as_os_str().is_empty() => continue,
            Ok(p) => {
                if p.extension().is_some_and(|x| x == "md")
                    && !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'))
                    && !p.components().any(|c| c.as_os_str() == ".git")
                {
                    dirty.insert(p);
                    last_event = Instant::now();
                }
                continue;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                watcher = None;
            }
        }
        // One operation at a time with the CLI and the API's jobs (same process with `sb serve`).
        let _operation = crate::server::operation_lock(&brain.home)?;

        if !dirty.is_empty() && last_event.elapsed() >= debounce {
            let paths: Vec<PathBuf> = std::mem::take(&mut dirty).into_iter().filter(|p| p.exists()).collect();
            match ingest::ingest_paths(brain, &paths) {
                Ok(r) => after_ingest(brain, r, &mut out),
                Err(e) => tracing::error!("ingest failed: {e:#}"),
            }
            sync_due = true;
        }
        // Send journal edits right away, and pick up the phone's regularly.
        if sync_on && (sync_due || last_sync.elapsed().as_secs() >= brain.cfg.sync.interval_minutes.max(1) * 60) {
            sync_due = false;
            last_sync = Instant::now();
            sync_journal(brain, &mut out);
        }
        if watcher.is_none() && last_poll.elapsed().as_secs() >= 30 {
            last_poll = Instant::now();
            match ingest::ingest_all(brain) {
                Ok(r) => after_ingest(brain, r, &mut out),
                Err(e) => tracing::error!("poll ingest failed: {e:#}"),
            }
        }

        if let Some(be) = &be
            && last_cal.elapsed().as_secs() >= brain.cfg.autonomy.calendar_sync_minutes * 60
        {
            last_cal = Instant::now();
            match calendar::sync(brain, be, brain.cfg.autonomy.calendar_writes == "auto") {
                Ok(r) => {
                    if r.busy_changed || r.user_deleted > 0 || r.user_moved > 0 {
                        out.replan = true;
                    }
                }
                Err(e) => tracing::warn!("calendar sync failed (will retry): {e:#}"),
            }
            // Event titles for the web and Android agenda: this month and the next.
            let today = brain.today();
            for day in [Some(today), today.with_day(1).and_then(|d| d.checked_add_months(chrono::Months::new(1)))]
                .into_iter()
                .flatten()
            {
                if let Err(e) = crate::api_workspace::cache_calendar_month(brain, be, day) {
                    tracing::warn!("event titles unavailable (will retry): {e:#}");
                }
            }
            if brain.cfg.calendar.tasks_sync {
                match crate::gtasks::sync(brain, be) {
                    Ok(r) if r.changes() > 0 => {
                        tracing::info!("{}", r.summary());
                        out.replan = true;
                    }
                    Ok(_) => {}
                    Err(e) => tracing::warn!("Google Tasks sync failed (will retry): {e:#}"),
                }
            }
        }

        // Calendars of the accounts ([[calendars]]): read only, no model.
        if !crate::agendas::agenda_accounts(brain).is_empty()
            && last_agenda.elapsed().as_secs() >= brain.cfg.autonomy.calendar_sync_minutes.max(5) * 60
        {
            last_agenda = Instant::now();
            match crate::agendas::connect_all(brain) {
                Ok(apis) => match crate::agendas::sync(brain, &|id| {
                    apis.get(id).map(|a| a as &dyn crate::agendas::AgendaApi)
                }) {
                    Ok(r) => {
                        for c in r.calendars.iter().filter(|c| c.error.is_some()) {
                            tracing::warn!("calendar {}/{}: {}", c.account, c.name, c.error.as_deref().unwrap_or(""));
                        }
                        for c in &r.changes {
                            out.messages.push(format!("Calendar: {}", crate::agendas::change_line(brain, c)));
                        }
                        out.messages.extend(r.tidied.iter().map(|l| format!("Calendar: {l}")));
                        if r.busy_changed {
                            out.replan = true;
                        }
                    }
                    Err(e) => tracing::warn!("calendars sync failed (will retry): {e:#}"),
                },
                Err(e) => tracing::warn!("calendar accounts unavailable: {e:#}"),
            }
        }

        // Mail: fetch only (no model). Reading with the model happens at ingestion time.
        if brain.cfg.mail.enabled
            && !crate::mail::mail_accounts(brain).is_empty()
            && last_mail.elapsed().as_secs() >= brain.cfg.mail.sync_minutes.max(5) * 60
        {
            last_mail = Instant::now();
            match crate::mail::connect_all(brain) {
                Ok(apis) => {
                    for (id, r) in crate::mail::sync_all(brain, &apis) {
                        match r {
                            Ok(r) if r.fetched > 0 => tracing::info!("mail {id}: {} new", r.fetched),
                            Ok(_) => {}
                            Err(e) => tracing::warn!("mail sync {id} failed (will retry): {e:#}"),
                        }
                    }
                }
                Err(e) => tracing::warn!("mail accounts unavailable: {e:#}"),
            }
        }

        if last_hourly.elapsed().as_secs() >= 3600 {
            last_hourly = Instant::now();
            // Syntheses: idempotent and free when nothing changed (written by the model).
            if !brain.llm_deferred {
                match crate::synth::scheduled(brain) {
                    Ok(paths) => out.messages.extend(paths.iter().map(|p| format!("Synthesis ready: {}", p.display()))),
                    Err(e) => tracing::warn!("synthesis failed: {e:#}"),
                }
            }
            // Missed sessions & new pending work trigger a replan; alerts are de-duplicated.
            if !planner::compute(brain)?.missed.is_empty() {
                out.replan = true;
            }
            out.messages.extend(briefing::alerts(brain)?);
            let pending: i64 =
                brain
                    .conn
                    .query_row("SELECT count(*) FROM blocks WHERE status='pending' AND present=1", [], |r| r.get(0))?;
            if pending > 0 && !brain.llm_deferred {
                let mut rep = ingest::IngestReport::default();
                if ingest::process_pending(brain, &mut rep).is_ok() {
                    rep.notes_written = crate::notes::regenerate_dirty(brain).unwrap_or(0);
                    after_ingest(brain, rep, &mut out);
                }
            }
        }

        if due_today(brain, "last_briefing_date", &brain.cfg.autonomy.briefing_time)? {
            match briefing::generate(brain, brain.today(), false) {
                Ok((p, _)) => out.messages.push(format!("Daily briefing ready: {}", p.display())),
                Err(e) => tracing::error!("briefing failed: {e:#}"),
            }
        }
        // Evening routine: bloc-notes (only what was added since the last pass), the day's
        // batch with the model, then the recap.
        if due_today(brain, "last_pad_date", &brain.cfg.autonomy.evening_time)? {
            kv_set(&brain.conn, "last_pad_date", &brain.today().to_string())?;
            match crate::pad::evening(brain) {
                Ok(r) if !r.is_empty() => {
                    out.messages.push(r.summary());
                    out.messages.extend(r.warnings.iter().map(|w| format!("Bloc-notes: {w}")));
                    if let Some(note) = &r.note {
                        match ingest::ingest_paths(brain, &[brain.vault().join(note)]) {
                            Ok(rep) => after_ingest(brain, rep, &mut out),
                            Err(e) => tracing::error!("bloc-notes ingest failed: {e:#}"),
                        }
                    }
                    out.replan = true;
                }
                Ok(_) => {}
                Err(e) => tracing::error!("bloc-notes pass failed: {e:#}"),
            }
            evening_routine(brain, &mut out);
        }
        if due_today(brain, "last_maintenance_date", &brain.cfg.autonomy.maintenance_time)? {
            match consolidate::run(brain, true) {
                Ok(r) => tracing::info!("maintenance: {r:?}"),
                Err(e) => {
                    tracing::error!("maintenance failed: {e:#}");
                    kv_set(&brain.conn, "last_maintenance_date", &brain.today().to_string())?;
                }
            }
        }

        if out.replan {
            out.replan = false;
            match replan(brain, be.as_ref()) {
                Ok(m) => out.messages.extend(m),
                Err(e) => tracing::error!("replan failed: {e:#}"),
            }
            // New or changed tasks reach the phone right away, not at the next 15-min tick.
            if let Some(be) = &be
                && brain.cfg.calendar.tasks_sync
                && let Err(e) = crate::gtasks::sync(brain, be)
            {
                tracing::warn!("Google Tasks sync failed (will retry): {e:#}");
            }
        }
        if !out.messages.is_empty() {
            briefing::notify(brain, &std::mem::take(&mut out.messages));
        }
        if last_heartbeat.elapsed().as_secs() >= 60 {
            last_heartbeat = Instant::now();
            kv_set(&brain.conn, "daemon_heartbeat", &ts(chrono::Utc::now()))?;
        }
    }
    kv_set(&brain.conn, "daemon_heartbeat", "1970-01-01T00:00:00Z")?;
    tracing::info!("daemon stopped cleanly");
    Ok(())
}

/// The day's batch and the evening recap. With `daemon_llm = false` and `evening_llm`,
/// the batch runs on a brain opened for it, the only one of the daemon with a provider.
fn evening_routine(brain: &Brain, out: &mut Outcome) {
    let opened;
    let b: &Brain = if brain.llm_deferred && brain.cfg.autonomy.evening_llm {
        match Brain::open(&brain.home) {
            Ok(x) => {
                opened = x;
                &opened
            }
            Err(e) => {
                tracing::error!("evening pass: cannot open the model: {e:#}");
                brain
            }
        }
    } else {
        brain
    };
    if !b.llm_deferred {
        match crate::evening::batch(b) {
            Ok((rep, msgs)) => {
                after_ingest(b, rep, out);
                out.messages.extend(msgs);
                out.replan = true;
            }
            Err(e) => tracing::error!("evening pass failed: {e:#}"),
        }
    }
    match crate::evening::generate(brain, brain.today()) {
        Ok((p, _)) => out.messages.push(format!("Evening recap ready: {}", p.display())),
        Err(e) => tracing::error!("evening recap failed: {e:#}"),
    }
}

/// `autonomy.daemon_llm = false`: no provider at all, so no code path can reach the
/// model; what needs it stays pending for a manual `sb ingest`.
pub fn without_model(brain: &mut Brain) {
    brain.provider = crate::inference::Provider::None;
    brain.llm_deferred = true;
    tracing::info!("model calls off (autonomy.daemon_llm = false): run `sb ingest` to process the rest");
}

/// Sync the journal with the phone and ingest what it wrote.
fn sync_journal(brain: &Brain, out: &mut Outcome) {
    match sync::sync(brain) {
        Ok(r) => {
            if r.committed || r.pushed || !r.pulled.is_empty() {
                tracing::info!("{}", r.summary());
            }
            let paths: Vec<PathBuf> =
                r.pulled.into_iter().filter(|p| p.exists() && p.extension().is_some_and(|x| x == "md")).collect();
            if !paths.is_empty() {
                match ingest::ingest_paths(brain, &paths) {
                    Ok(rep) => after_ingest(brain, rep, out),
                    Err(e) => tracing::error!("ingest after sync failed: {e:#}"),
                }
            }
            if !r.review.is_empty() {
                out.messages.push(format!("Journal edited on both sides, both versions kept: {}", r.review.join(", ")));
            }
        }
        Err(e) => tracing::warn!("journal sync failed (will retry): {e:#}"),
    }
}

fn after_ingest(brain: &Brain, r: ingest::IngestReport, out: &mut Outcome) {
    if r.files_changed == 0 && r.llm_calls == 0 && r.stats.tasks_created == 0 {
        return;
    }
    if brain.cfg.ingest.auto_connect && r.stats.entities_created > 0 && !brain.llm_deferred {
        match crate::connect::run(brain, false) {
            Ok(c) if !c.skipped => {
                tracing::info!("connected ideas: {} link(s), {} placed in themes", c.links, c.placed)
            }
            Ok(_) => {}
            Err(e) => tracing::warn!("connection pass failed: {e:#}"),
        }
    }
    tracing::info!(
        "ingested {} changed file(s): {} new blocks, {} model call(s), {} task(s) created, {} updated, {} memories",
        r.files_changed,
        r.new_blocks,
        r.llm_calls,
        r.stats.tasks_created,
        r.stats.tasks_updated,
        r.stats.memories_created
    );
    for w in &r.warnings {
        tracing::warn!("{w}");
    }
    if r.stats.tasks_created + r.stats.tasks_updated > 0 {
        out.replan = true;
        // A task for an event already in your calendars is cancelled at once.
        match crate::agendas::dedup::tidy(brain) {
            Ok(lines) => out.messages.extend(lines.into_iter().map(|l| format!("Calendar: {l}"))),
            Err(e) => tracing::warn!("duplicate check failed: {e:#}"),
        }
    }
    out.messages.extend(r.stats.ignored.iter().map(|s| format!("Note: {s}")));
}
