//! The one object the Tauri commands touch.
//!
//! ## Why the commands do not own the tracker
//!
//! The tracker lives on the sampler thread (see `service.rs`): one thread reads
//! the desktop, classifies, and feeds the timer. A command arriving on the IPC
//! thread therefore cannot call `StudyTracker::command` directly without either
//! a lock around the whole reducer or a second copy of the state. Both are bad:
//! a lock means the sampler waits for a WebView call, and a second copy means two
//! timers that will eventually disagree.
//!
//! So a command becomes a value on the same queue samples already travel through.
//! The sampler drains it at the top of its tick and applies it with the tick's
//! timestamp. Consequences, all of them wanted:
//!
//! * a command is ordered against samples by the same rules that reject an
//!   out-of-order sample, so "pause" cannot arrive before the sample it follows;
//! * nothing on the IPC path blocks the sampler for longer than a `push`;
//! * **the WebView never holds state**. It sends an intent and receives a
//!   snapshot; there is no field it could set.
//!
//! The cost is that a command is applied on the next tick, up to one poll
//! interval (2 s) later. For buttons a human presses, that reads as instant; the
//! tests drive the clock, so they do not wait for it.
//!
//! ## Wall clock vs monotonic clock
//!
//! Two clocks, on purpose:
//!
//! * the **monotonic** clock (`Clock::monotonic_ms`) orders samples and commands.
//!   It must never jump, because a jump would either credit phantom time or look
//!   like a backwards step and be discarded.
//! * the **wall** clock (`Clock::unix_ms`) dates a round for history and for the
//!   local day. It is allowed to jump (a user changing the timezone), and a round
//!   is bucketed by the day it *ended* on.
//!
//! Mixing them is the classic way to get a timer that loses an hour at a DST
//! boundary, so they are separate methods here and used for separate things.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::history::{DayTotals, HistoryError, RoundRecord, StudyHistory};
use super::ipc::{
    AwarenessConfig, CommandError, CommandOutcome, CompanionCue, ContextSnapshot, SceneView,
    TimerView, SCHEMA_VERSION,
};
use super::scene::SceneVerdict;
use super::service::{ContextService, ServiceSnapshot};
use super::settings::{LoadOutcome, SaveError, SettingsStore};
use super::study::StudyApp;
use super::tracker::{RoundEnd, TimerState, TrackerCommand, TrackerSnapshot};


/// Something the WebView is told about, as it happens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackendEvent {
    /// The published state changed.
    State(ContextSnapshot),
    /// A one-shot line to show.
    Cue(CompanionCue),
}

/// How the state reports the health of its inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Health {
    Ok,
    /// Sensing works but something is degraded (no first sample yet, settings
    /// had to be recovered, history is failing).
    Degraded,
    /// Sensing is switched off by the user.
    Disabled,
}

impl Health {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Degraded => "degraded",
            Self::Disabled => "disabled",
        }
    }
}

/// A telemetry-free counter set, exposed so a test can assert "no duplicate
/// statistics" against the backend rather than only against the panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AwarenessCounters {
    /// Snapshots built for the WebView.
    pub snapshots_published: u64,
    /// Commands accepted.
    pub commands_applied: u64,
    /// Commands that were a no-op because of the current state.
    pub commands_ignored: u64,
    /// Rounds written to the history.
    pub rounds_recorded: u64,
    /// Rounds the database already had (a retry that was absorbed).
    pub rounds_duplicate: u64,
    /// Cues handed to the panel.
    pub cues_emitted: u64,
}

/// Shared between the IPC thread and the sampler thread.
struct Inner {
    config: Mutex<AwarenessConfig>,
    /// Latest published state. `None` before the first sample.
    latest: Mutex<Option<ContextSnapshot>>,
    /// Cues the panel has not been told about yet.
    pending_cues: Mutex<Vec<CompanionCue>>,
    counters: Mutex<AwarenessCounters>,
    /// Bumped whenever the config changes, so the sampler can spot it.
    config_generation: AtomicU64,
    /// The local day the `today` figures are for.
    local_day: Mutex<String>,
    /// A recovered settings file, reported once.
    settings_note: Mutex<Option<String>>,
    /// A history failure, reported until the next successful write.
    history_note: Mutex<Option<String>>,
    /// When the current round started, on the wall clock. Set by the sampler when
    /// a round opens.
    round_started_at_unix: Mutex<Option<(String, i64)>>,
    /// The application the current round belongs to.
    round_app: Mutex<Option<StudyApp>>,
    /// The history database. Lives here rather than on the outer struct because
    /// the sampler thread — which writes rounds — only has the `Arc<Inner>`.
    history: Mutex<Option<StudyHistory>>,
    /// Where `active-round.json` lives. The sampler thread writes it; startup
    /// recovery reads it.
    data_dir: PathBuf,
    /// Throttles the checkpoint write; it is a small file, not a journal.
    last_checkpoint: Mutex<Option<Instant>>,
    stopped: AtomicBool,
}

impl Inner {
    /// The serial the tracker should start numbering completion events from.
    ///
    /// Reads it from the store, which persists it: the value returned here is
    /// already committed, so a crash right after this call still leaves the next
    /// launch starting past it.
    ///
    /// `None` means there is no store or it cannot be written. The caller then
    /// leaves the tracker at its default, which is one: with no persistence the
    /// ids only have to be unique within the process, and they are.
    fn take_event_serial(&self) -> Option<u64> {
        let mut guard = self.history.lock().ok()?;
        let history = guard.as_mut()?;
        history.next_session_serial().ok()
    }

    fn counters(&self) -> AwarenessCounters {
        self.counters
            .lock()
            .map(|guard| *guard)
            .unwrap_or_default()
    }

    fn bump<F: FnOnce(&mut AwarenessCounters)>(&self, edit: F) {
        if let Ok(mut guard) = self.counters.lock() {
            edit(&mut guard);
        }
    }

    fn push_cue(&self, cue: CompanionCue) {
        if let Ok(mut guard) = self.pending_cues.lock() {
            // A panel that never drains must not leak. Reminders per round are
            // few; sixteen is slack.
            if guard.len() >= 16 {
                guard.remove(0);
            }
            guard.push(cue);
        }
    }

    fn take_cues(&self) -> Vec<CompanionCue> {
        self.pending_cues
            .lock()
            .map(|mut guard| std::mem::take(&mut *guard))
            .unwrap_or_default()
    }
}

/// The backend the Tauri commands are registered against.
pub struct AwarenessState {
    inner: Arc<Inner>,
    /// The settings document.
    settings: SettingsStore,
    /// The sampling service. `None` when sensing is disabled.
    service: Mutex<Option<ContextService>>,
    /// An observer installed before the sampler existed. Moved into the service
    /// on the first start, then cleared.
    pending_observer: Mutex<Option<Box<dyn Fn(&ServiceSnapshot) + Send>>>,
    /// The wall clock, used only for dating rounds.
    wall_clock: Arc<dyn Fn() -> i64 + Send + Sync>,
    /// The local calendar day, derived from the same wall clock. Kept as its own
    /// function so a test can name a day without having to fake a timezone.
    local_day_fn: Arc<dyn Fn() -> String + Send + Sync>,
    /// Injected monotonic clock for commands. The sampler has its own; this one
    /// only stamps queue entries.
    command_clock: Box<dyn Fn() -> u64 + Send + Sync>,
    /// This instance's identity, for the panel's stale-merge guard.
    stream_id: String,
    /// How often the sampler looks at the desktop. Two seconds in production;
    /// tests shorten it so a virtual 45-minute round finishes in a test run.
    poll_interval: std::time::Duration,
}

impl AwarenessState {
    /// Build a state that will start a real Windows sampler on `start`.
    #[cfg(windows)]
    pub fn production(data_dir: impl AsRef<std::path::Path>) -> Self {
        let dir = data_dir.as_ref().to_path_buf();
        let settings = SettingsStore::in_dir(&dir);
        let (config, outcome) = settings.load();
        let state = Self::with_stores(settings, config, outcome, &dir);
        state.recover_active_round();
        state
    }

    /// Build a state from explicit parts. Used by tests and by the mock path.
    pub fn with_stores(
        settings: SettingsStore,
        config: AwarenessConfig,
        outcome: LoadOutcome,
        data_dir: &std::path::Path,
    ) -> Self {
        let history = StudyHistory::open(super::history::default_history_path(data_dir)).ok();
        let note = match outcome {
            LoadOutcome::Recovered => Some("settings_recovered".to_string()),
            _ => None,
        };
        Self {
            inner: Arc::new(Inner {
                config: Mutex::new(config),
                latest: Mutex::new(None),
                pending_cues: Mutex::new(Vec::new()),
                counters: Mutex::new(AwarenessCounters::default()),
                config_generation: AtomicU64::new(0),
                local_day: Mutex::new(String::new()),
                settings_note: Mutex::new(note),
                history_note: Mutex::new(None),
                round_started_at_unix: Mutex::new(None),
                round_app: Mutex::new(None),
                history: Mutex::new(history),
                data_dir: data_dir.to_path_buf(),
                last_checkpoint: Mutex::new(None),
                stopped: AtomicBool::new(true),
            }),
            settings,
            service: Mutex::new(None),
            pending_observer: Mutex::new(None),
            wall_clock: Arc::new(default_wall_clock),
            local_day_fn: Arc::new(default_local_day),
            command_clock: Box::new(default_monotonic_clock),
            stream_id: new_stream_id(),
            poll_interval: DEFAULT_POLL_INTERVAL,
        }
    }

    /// Shorten the sampling period. Tests use it; production keeps 2 s, which is
    /// the interval `SceneConfig`'s gap budget is calibrated against.
    pub fn with_poll_interval(mut self, interval: std::time::Duration) -> Self {
        self.poll_interval = interval;
        self
    }

    /// Override the clocks. Tests need a frozen wall clock and a driven monotonic
    /// one; nothing in production calls this.
    pub fn with_clocks(
        mut self,
        wall: Box<dyn Fn() -> i64 + Send + Sync>,
        monotonic: Box<dyn Fn() -> u64 + Send + Sync>,
    ) -> Self {
        self.wall_clock = Arc::from(wall);
        self.command_clock = monotonic;
        self
    }

    /// Pin the calendar day. Pairs with `with_clocks`: a frozen instant still
    /// falls on whatever local date the machine has, and a test that asserts
    /// "the round landed on this day" must not depend on the machine's timezone.
    pub fn with_local_day(mut self, day: impl Into<String>) -> Self {
        let day = day.into();
        self.local_day_fn = Arc::new(move || day.clone());
        self
    }

    pub fn stream_id(&self) -> &str {
        &self.stream_id
    }

    /// The directory the settings file and the round database live in.
    ///
    /// Exposed because the two stores are the state's, not the caller's: a
    /// caller that wants to inspect or relocate them should ask here rather than
    /// rebuild the path and drift from `default_history_path`.
    pub fn data_dir(&self) -> &std::path::Path {
        self.settings.dir()
    }

    pub fn config(&self) -> AwarenessConfig {
        self.inner
            .config
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    pub fn counters(&self) -> AwarenessCounters {
        self.inner.counters()
    }

    /// Install the push sink before the sampler starts.
    ///
    /// The callback is handed to the service, which invokes it on the sampler
    /// thread after every tick. It must therefore be cheap and must not call back
    /// into `AwarenessState::send` (which takes the service lock).
    pub fn set_observer(&self, observer: Box<dyn Fn(&ServiceSnapshot) + Send>) {
        let mut guard = match self.service.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        // Install on the live service if there is one; otherwise remember it for
        // the service the next `ensure_started_with` creates.
        match guard.as_mut() {
            Some(service) => service.set_observer(observer),
            None => {
                let mut pending = match self.pending_observer.lock() {
                    Ok(guard) => guard,
                    Err(poisoned) => poisoned.into_inner(),
                };
                *pending = Some(observer);
            }
        }
    }

    /// Start the sampler for the current config, if sensing is on.
    ///
    /// Idempotent, and it holds the service lock across the start so two calls
    /// cannot both see `None`. If a service already exists but sensing is off it
    /// is stopped and dropped; the sampler's own guards make a duplicate
    /// impossible even if this is called from two threads.
    #[cfg(windows)]
    pub fn ensure_started(&self) {
        self.ensure_started_with(self.production_source());
    }

    /// The real sensor, optionally with its foreground reading forced.
    ///
    /// `--force-scene=study` is used by the native IPC acceptance run: it drives
    /// the shipping window over CDP, so the foreground is the test driver's own
    /// console rather than a study app, and without this every round would be
    /// paused by the next sample. A normal launch passes no argument and senses
    /// the real desktop.
    fn production_source(&self) -> Box<dyn super::ContextSource + Send> {
        let inner = super::WindowsContextSource::with_system_clock();
        let forced = std::env::args()
            .skip(1)
            .find_map(|arg| arg.strip_prefix("--force-scene=").map(str::to_string));
        match forced.as_deref() {
            Some("study") => Box::new(super::ForcedSceneSource::study(
                inner,
                super::StudyApp::VsCode,
            )),
            _ => Box::new(inner),
        }
    }

    /// The serial the tracker should start numbering completion events from.
    ///
    /// Takes one from the store, which persists it before returning. That is
    /// deliberate: the value is consumed before the first round exists, so a
    /// crash between the two still leaves the next launch starting past it.
    fn next_event_serial(&self) -> Option<u64> {
        self.inner.take_event_serial()
    }

    /// Start with an injected source. The mock and the tests use this.
    pub fn ensure_started_with(&self, mut source: Box<dyn super::ContextSource + Send>) {
        let config = self.config();
        let mut guard = match self.service.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };

        if !config.enabled {
            if let Some(mut service) = guard.take() {
                service.stop();
            }
            self.inner.stopped.store(true, Ordering::SeqCst);
            return;
        }

        if guard.is_some() {
            return;
        }

        let mut service = ContextService::with_tracker(
            super::SceneConfig::default(),
            config.tracker_config(),
            self.poll_interval,
        );
        // Seed the tracker's event numbering from the store, so this launch can
        // never hand out an id a previous launch already used. Taking a serial
        // here also persists it, which is what makes the guarantee hold even if
        // the process is killed before the first round ends.
        if let Some(serial) = self.next_event_serial() {
            service.set_event_serial(serial);
        }
        // Two observers would be one too many: the service takes exactly one.
        // The state's own bookkeeping runs first (it fills `latest`), and the
        // caller's sink runs second, reading that filled state.
        let shared = self.inner.clone();
        let wall_clock = self.wall_clock.clone();
        let local_day_fn = self.local_day_fn.clone();
        // The service owns the tracker, so the acknowledgement queue belongs to
        // it too. Taking the handle before installing the observer keeps the
        // observer from having to reach back into `service` while the service is
        // running the callback.
        let acks_sink = Some(service.ack_sink());
        let external = self
            .pending_observer
            .lock()
            .ok()
            .and_then(|mut guard| guard.take());
        service.set_observer(Box::new(move |snapshot: &ServiceSnapshot| {
            let acks = on_sample(&shared, snapshot, &wall_clock, &local_day_fn);
            // Hand the acknowledgements to the service, which owns the tracker.
            // It applies them at the top of the next tick; until then the round
            // is in both the queue and the database, which is the harmless
            // direction to be wrong in.
            if let Some(push) = acks_sink.as_ref() {
                push(acks);
            }
            if let Some(observer) = external.as_ref() {
                observer(snapshot);
            }
        }));
        service.start_with(std::mem::replace(
            &mut source,
            Box::new(super::mock::MockContextSource::empty()),
        ));
        *guard = Some(service);
        self.inner.stopped.store(false, Ordering::SeqCst);
    }

    /// Stop the sampler and persist nothing (history is written as rounds end).
    pub fn stop(&self) {
        let mut guard = match self.service.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(mut service) = guard.take() {
            service.stop();
        }
        self.inner.stopped.store(true, Ordering::SeqCst);
    }

    /// Stop the sampler, flush anything it had finished, then checkpoint and
    /// close the database. Idempotent; called from the app's exit path.
    pub fn shutdown(&self) {
        let last = {
            let guard = match self.service.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            guard.as_ref().and_then(|service| service.snapshot())
        };
        self.stop();
        if let Some(timer) = last.and_then(|snapshot| snapshot.timer) {
            let config = self.config();
            let day = self.local_day();
            let wall_now = (self.wall_clock)();
            let _ = record_if_finished(&self.inner, &config, &timer, &day, wall_now);
        }
        self.close_history();
    }

    /// Close the SQLite connection after a final WAL checkpoint.
    ///
    /// Dropping the connection without this leaves the `-wal` file for the next
    /// launch to recover; both are durable, but a clean checkpoint makes the exit
    /// observable in the acceptance run and releases the file immediately.
    pub fn close_history(&self) {
        if let Ok(mut guard) = self.inner.history.lock() {
            if let Some(mut store) = guard.take() {
                store.checkpoint();
            }
        }
    }

    /// Turn a checkpoint left by a previous process into an `interrupted` round.
    ///
    /// Only the elapsed focus is recovered — the tracker's pause/restart-gate
    /// state is not replayed, because resuming a half-finished round across a
    /// restart would change `RestartGate` semantics. The round is keyed on its
    /// session id, so a second launch cannot record it twice.
    pub fn recover_active_round(&self) {
        let path = self.inner.data_dir.join(ACTIVE_ROUND_FILE);
        let Ok(bytes) = std::fs::read(&path) else {
            return;
        };
        let _ = std::fs::remove_file(&path);
        let Ok(checkpoint) = serde_json::from_slice::<ActiveRoundCheckpoint>(&bytes) else {
            return;
        };
        let now = (self.wall_clock)();
        if checkpoint.focus_ms < CHECKPOINT_MIN_FOCUS_MS
            || now.saturating_sub(checkpoint.saved_at_ms) > CHECKPOINT_MAX_AGE_MS
        {
            return;
        }
        let record = RoundRecord {
            session_id: format!("recovered:{}:{}", checkpoint.round_id, checkpoint.started_at_ms),
            started_at_ms: checkpoint.started_at_ms,
            ended_at_ms: checkpoint.saved_at_ms,
            focus_duration_ms: checkpoint.focus_ms as i64,
            ended_by: RoundEnd::Interrupted,
            application: checkpoint.application,
            local_day: checkpoint.local_day,
        };
        let mut recorded = false;
        if let Ok(mut guard) = self.inner.history.lock() {
            if let Some(store) = guard.as_mut() {
                recorded = matches!(store.record(&record), Ok(true));
            }
        }
        if recorded {
            if let Ok(mut note) = self.inner.history_note.lock() {
                *note = Some("active_round_recovered".to_string());
            }
        }
    }

    /// The most recent snapshot, or a defined warming-up one.
    pub fn snapshot(&self) -> ContextSnapshot {
        if let Some(snapshot) = self
            .inner
            .latest
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
        {
            return snapshot;
        }
        let config = self.config();
        let day = self.local_day();
        let today = self.day_totals(&day);
        let stored = self
            .inner
            .history
            .lock()
            .ok()
            .and_then(|guard| guard.as_ref().and_then(|history| history.count().ok()))
            .unwrap_or(0);
        let mut snapshot =
            ContextSnapshot::warming_up(self.stream_id.clone(), 0, &config, today, day);
        snapshot.stored_rounds = stored;
        snapshot
    }

    /// Apply a command, returning the state afterwards.
    ///
    /// Two shapes of command:
    ///
    /// * those the tracker must see (`start`, `pause`, `resume`, `finish`, the
    ///   break answers) go on the service queue and are applied by the sampler;
    /// * those that only touch configuration (`set_config`) or the store
    ///   (`clear_history`) are applied here, synchronously, because the caller
    ///   needs to see the result immediately.
    ///
    /// The returned snapshot is therefore always *current state*, not the result
    /// of the command — for a queued command it may be one tick behind. The
    /// panel does not depend on the return value for anything it cannot also see
    /// in the next pushed snapshot.
    pub fn send(&self, command: UiCommand) -> CommandOutcome {
        match command {
            UiCommand::StartRound => self.queue(TrackerCommand::StartRound),
            UiCommand::Pause => self.queue(TrackerCommand::Pause),
            UiCommand::Resume => self.queue(TrackerCommand::Resume),
            UiCommand::FinishRound => self.queue(TrackerCommand::FinishRound),
            UiCommand::AcceptBreak => self.queue(TrackerCommand::AcceptBreak),
            UiCommand::SnoozeBreak => self.queue(TrackerCommand::SnoozeBreak),
            UiCommand::DismissBreak => self.queue(TrackerCommand::DismissBreak),
            UiCommand::SkipBreak => self.queue(TrackerCommand::SkipBreak),
            UiCommand::DebugForceBreakDue => self.queue(TrackerCommand::DebugForceBreakDue),
            UiCommand::SetConfig(config) => self.set_config(config),
            UiCommand::ClearHistory { confirm } => self.clear_history(confirm),
        }
    }

    fn queue(&self, command: TrackerCommand) -> CommandOutcome {
        let config = self.config();
        if !config.enabled && !matches!(command, TrackerCommand::FinishRound) {
            // With sensing off there is no sampler to drain the queue, so a
            // start would look accepted and never happen. Finishing is still
            // allowed: it closes a round that was opened before sensing stopped.
            return CommandOutcome {
                ok: false,
                snapshot: self.snapshot(),
                error: Some(CommandError::new(
                    "awareness_disabled",
                    "场景感知已关闭，自动计时不可用",
                )),
            };
        }
        let guard = match self.service.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let Some(service) = guard.as_ref() else {
            return CommandOutcome {
                ok: false,
                snapshot: self.snapshot(),
                error: Some(CommandError::new(
                    "service_unavailable",
                    "计时服务尚未启动",
                )),
            };
        };
        let at_ms = (self.command_clock)();
        let before = self.snapshot();
        service.send(command, at_ms);
        // "Applied" here means "queued": the sampler applies it on its next tick,
        // which is at most one interval away. Whether it changes anything is the
        // tracker's decision, so this cannot report a no-op.
        let _ = before;
        self.inner.bump(|counters| counters.commands_applied += 1);
        CommandOutcome {
            ok: true,
            snapshot: self.snapshot(),
            error: None,
        }
    }

    fn set_config(&self, config: AwarenessConfig) -> CommandOutcome {
        if let Err(error) = config.validate() {
            return CommandOutcome {
                ok: false,
                snapshot: self.snapshot(),
                error: Some(CommandError::for_config(error)),
            };
        }

        // Persist first: a config that is applied but not saved would silently
        // revert on the next launch, which is worse than not applying it at all.
        if let Err(error) = self.settings.save(&config) {
            let (code, message) = match error {
                SaveError::Invalid(inner) => (inner.code(), inner.message().to_string()),
                SaveError::Io => ("settings_write_failed", "设置无法写入磁盘".to_string()),
            };
            return CommandOutcome {
                ok: false,
                snapshot: self.snapshot(),
                error: Some(CommandError {
                    code: code.to_string(),
                    message,
                    field: None,
                }),
            };
        }

        let enabled_before = self.config().enabled;
        if let Ok(mut guard) = self.inner.config.lock() {
            *guard = config.clone();
        }
        self.inner.config_generation.fetch_add(1, Ordering::SeqCst);

        // Switching sensing off must stop the sampler; switching it on must start
        // one. Both go through the same idempotent path so a redundant save does
        // not spawn a second thread.
        if enabled_before != config.enabled {
            if config.enabled {
                #[cfg(windows)]
                self.ensure_started();
            } else {
                self.stop();
            }
        }

        // A changed focus target takes effect on the next round. Changing it
        // mid-round would either retroactively move the target under a round that
        // already reminded (re-arming the same reminder) or silently keep the old
        // one; leaving the running round alone is the only option that cannot
        // double-remind. Stated in the Day 4 report.
        CommandOutcome {
            ok: true,
            snapshot: self.snapshot(),
            error: None,
        }
    }

    fn clear_history(&self, confirm: bool) -> CommandOutcome {
        if !confirm {
            return CommandOutcome {
                ok: false,
                snapshot: self.snapshot(),
                error: Some(CommandError::new(
                    "confirmation_required",
                    "清除学习记录需要确认",
                )),
            };
        }
        // End the live round first. Otherwise the in-flight round would be
        // written on completion and the total the user just cleared would come
        // back a few minutes later.
        if let Ok(guard) = self.service.lock() {
            if let Some(service) = guard.as_ref() {
                let at_ms = (self.command_clock)();
                service.send(TrackerCommand::FinishRound, at_ms);
                // `FinishRound` puts the round it closed on the pending queue.
                // Both commands are drained in order on the same tick, so this
                // drops that round too — which is what "clear" means.
                service.send(TrackerCommand::DiscardPendingRounds, at_ms);
            }
        }

        let mut cleared = 0u32;
        let mut failed = false;
        if let Ok(mut guard) = self.inner.history.lock() {
            match guard.as_mut() {
                Some(history) => match history.clear() {
                    Ok(count) => cleared = count,
                    Err(_) => failed = true,
                },
                None => failed = true,
            }
        }
        if failed {
            return CommandOutcome {
                ok: false,
                snapshot: self.snapshot(),
                error: Some(CommandError::new(
                    HistoryError::QueryFailed.code(),
                    "学习记录清除失败",
                )),
            };
        }
        let _ = cleared;
        // Drop the cached snapshot so the next one rebuilds `today` from the now
        // empty database rather than serving the stale total.
        if let Ok(mut guard) = self.inner.latest.lock() {
            *guard = None;
        }
        CommandOutcome {
            ok: true,
            snapshot: self.snapshot(),
            error: None,
        }
    }

    /// Drain the cues the panel has not seen.
    pub fn take_cues(&self) -> Vec<CompanionCue> {
        let cues = self.inner.take_cues();
        self.inner
            .bump(|counters| counters.cues_emitted += cues.len() as u64);
        cues
    }

    /// The health the panel should show.
    pub fn health(&self) -> (Health, Option<String>) {
        let config = self.config();
        if !config.enabled {
            return (Health::Disabled, None);
        }
        if let Some(note) = self.inner.settings_note.lock().ok().and_then(|g| g.clone()) {
            return (Health::Degraded, Some(note));
        }
        if let Some(note) = self.inner.history_note.lock().ok().and_then(|g| g.clone()) {
            return (Health::Degraded, Some(note));
        }
        if self.inner.latest.lock().map(|g| g.is_none()).unwrap_or(true) {
            return (Health::Degraded, Some("warming_up".to_string()));
        }
        (Health::Ok, None)
    }

    fn local_day(&self) -> String {
        if let Ok(guard) = self.inner.local_day.lock() {
            if !guard.is_empty() {
                return guard.clone();
            }
        }
        String::new()
    }

    fn day_totals(&self, day: &str) -> DayTotals {
        if day.is_empty() {
            return DayTotals::default();
        }
        self.inner.history
            .lock()
            .ok()
            .and_then(|guard| {
                guard
                    .as_ref()
                    .and_then(|history| history.day_totals(day).ok())
            })
            .unwrap_or_default()
    }
}

/// A command from the WebView.
///
/// The eight tracker commands plus the two that are about configuration or
/// storage. Kept as one enum so the IPC layer has one entry point and one place
/// to add a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiCommand {
    StartRound,
    Pause,
    Resume,
    FinishRound,
    AcceptBreak,
    SnoozeBreak,
    DismissBreak,
    SkipBreak,
    /// Test-only shortcut, reachable only through the guarded debug command.
    DebugForceBreakDue,
    SetConfig(AwarenessConfig),
    ClearHistory { confirm: bool },
}

// --- the sampler-side glue --------------------------------------------------

/// Called by the service after every tick, on the sampler thread.
///
/// This is where the three layers meet in one direction only: the service
/// reports what it has, this function decides what the panel sees and what the
/// history records. Nothing here reads the desktop.
///
/// Returns the completion-event ids whose row is now committed, for the service
/// to acknowledge against the tracker. Empty on almost every tick.
fn on_sample(
    inner: &Arc<Inner>,
    service_snapshot: &ServiceSnapshot,
    wall_clock: &Arc<dyn Fn() -> i64 + Send + Sync>,
    local_day_fn: &Arc<dyn Fn() -> String + Send + Sync>,
) -> Vec<u64> {
    let config = inner
        .config
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or_default();
    let wall_now = wall_clock();
    let day = local_day_fn();

    if let Ok(mut guard) = inner.local_day.lock() {
        *guard = day.clone();
    }

    let Some(timer) = service_snapshot.timer.as_ref() else {
        return Vec::new();
    };

    let acknowledged = record_if_finished(inner, &config, timer, &day, wall_now);
    track_round_context(inner, &service_snapshot.verdict, timer, wall_now);
    checkpoint_active_round(inner, timer, &day, wall_now);

    // Cues the tracker raised. The service queues them too; this is the path the
    // panel uses, and it converts to the UI shape once, here.
    for timed in service_snapshot.pending_cues.iter() {
        inner.push_cue(CompanionCue::from_timer(&timed.cue, wall_now));
    }

    let (health, code) = health_of(inner, &config);
    let revision = inner
        .counters
        .lock()
        .map(|mut counters| {
            counters.snapshots_published += 1;
            counters.snapshots_published
        })
        .unwrap_or(0);

    let today = {
        let history = inner.history.lock();
        history
            .ok()
            .and_then(|guard| {
                guard
                    .as_ref()
                    .and_then(|store| store.day_totals(&day).ok())
            })
            .unwrap_or_default()
    };
    let stored = inner
        .history
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().and_then(|store| store.count().ok()))
        .unwrap_or(0);

    let snapshot = ContextSnapshot {
        schema_version: SCHEMA_VERSION,
        stream_id: String::new(), // filled by the caller's identity below
        revision,
        enabled: config.enabled,
        scene: SceneView::from_verdict(&service_snapshot.verdict, config.enabled),
        timer: TimerView::from_snapshot(timer).with_config(&config),
        today,
        local_day: day,
        stored_rounds: stored,
        health: health.as_str().to_string(),
        health_code: code,
    };
    if let Ok(mut guard) = inner.latest.lock() {
        // The stream id is stable for the life of the process, so it is written
        // once by the first publish and preserved afterwards.
        let stream = guard
            .as_ref()
            .map(|previous| previous.stream_id.clone())
            .unwrap_or_default();
        let mut snapshot = snapshot;
        snapshot.stream_id = stream;
        *guard = Some(snapshot);
    }

    acknowledged
}

const ACTIVE_ROUND_FILE: &str = "active-round.json";
const CHECKPOINT_INTERVAL: Duration = Duration::from_secs(5);
const CHECKPOINT_MIN_FOCUS_MS: u64 = 30_000;
const CHECKPOINT_MAX_AGE_MS: i64 = 24 * 60 * 60 * 1000;

/// The in-progress round, written so a crash costs seconds rather than the whole
/// session. It deliberately carries only what a history row needs: the tracker's
/// gate and reminder state are not replayed on startup.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActiveRoundCheckpoint {
    round_id: String,
    started_at_ms: i64,
    focus_ms: u64,
    application: Option<String>,
    local_day: String,
    saved_at_ms: i64,
}

/// Write the checkpoint at most every [`CHECKPOINT_INTERVAL`].
///
/// Short rounds (the acceptance runs finish in seconds) never reach the minimum
/// elapsed time, so a test that kills the process mid-round cannot leave a file
/// that a later run would turn into phantom study time.
fn checkpoint_active_round(
    inner: &Arc<Inner>,
    timer: &TrackerSnapshot,
    day: &str,
    wall_now: i64,
) {
    let path = inner.data_dir.join(ACTIVE_ROUND_FILE);
    if timer.state != TimerState::Running {
        if path.exists() {
            let _ = std::fs::remove_file(&path);
        }
        return;
    }
    if timer.focus_elapsed_ms < CHECKPOINT_MIN_FOCUS_MS {
        return;
    }
    let Some(round_id) = timer.round_id.clone() else {
        return;
    };

    let due = match inner.last_checkpoint.lock() {
        Ok(mut guard) => {
            let due = guard.map(|at| at.elapsed() >= CHECKPOINT_INTERVAL).unwrap_or(true);
            if due {
                *guard = Some(Instant::now());
            }
            due
        }
        Err(_) => false,
    };
    if !due {
        return;
    }

    let started_at_ms = inner
        .round_started_at_unix
        .lock()
        .ok()
        .and_then(|guard| {
            guard
                .as_ref()
                .filter(|(id, _)| id == &round_id)
                .map(|(_, at)| *at)
        })
        .unwrap_or(wall_now);
    let application = inner
        .round_app
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(|app| app.id().to_string()));

    let checkpoint = ActiveRoundCheckpoint {
        round_id,
        started_at_ms,
        focus_ms: timer.focus_elapsed_ms,
        application,
        local_day: day.to_string(),
        saved_at_ms: wall_now,
    };
    let Ok(bytes) = serde_json::to_vec_pretty(&checkpoint) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, bytes).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

/// Note when the current round started, and which app it belongs to.
fn track_round_context(
    inner: &Arc<Inner>,
    verdict: &SceneVerdict,
    timer: &TrackerSnapshot,
    wall_now: i64,
) {
    let current = timer.round_id.clone();
    let mut started = match inner.round_started_at_unix.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    match (&current, started.as_ref()) {
        (Some(id), Some((known, _))) if known == id => {}
        (Some(id), _) => {
            *started = Some((id.clone(), wall_now));
        }
        (None, Some(_)) => {
            *started = None;
        }
        (None, None) => {}
    }
    drop(started);

    if let Ok(mut guard) = inner.round_app.lock() {
        // Kept until the round ends, so a round that loses its context still
        // records the application it belonged to.
        if let Some(app) = verdict.study_app {
            *guard = Some(app);
        } else if current.is_none() {
            *guard = None;
        }
    }
}

/// Write every finished round the tracker is still holding, then acknowledge it.
///
/// Runs on every tick and is a no-op when the queue is empty.
///
/// The contract with the tracker is deliberately one-directional: this function
/// never constructs the set of rounds to write from anything except
/// `timer.finished_rounds`, and it only calls `acknowledge` after
/// `StudyHistory::record` returned `Ok`. Everything else follows from that:
///
/// * a round that ends while another is still unwritten is written on the same
///   tick, in order, because both are in the queue;
/// * a write that fails leaves its entry in the queue, so the next tick retries
///   it — there is no separate "retry list" to keep in sync;
/// * a write that succeeds but was already there (`Ok(false)`) is acknowledged
///   too: the row exists, which is all the acknowledgement means.
///
/// The acknowledgement has to travel back into the tracker, which lives on the
/// sampler thread, so the queue handed to this function is a snapshot and the
/// outcome is returned as a list of ids for the caller to apply.
fn record_if_finished(
    inner: &Arc<Inner>,
    config: &AwarenessConfig,
    timer: &TrackerSnapshot,
    day: &str,
    wall_now: i64,
) -> Vec<u64> {
    let mut acknowledged = Vec::new();
    if timer.finished_rounds.is_empty() {
        return acknowledged;
    }

    let started_at_for = |round_id: &str| -> i64 {
        inner
            .round_started_at_unix
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
            .filter(|(id, _)| id == round_id)
            .map(|(_, at)| at)
            // A round that ended before it was ever seen starting: treat its
            // start as its end, so the duration column is never negative.
            .unwrap_or(wall_now)
    };
    let application = if config.enabled {
        inner
            .round_app
            .lock()
            .ok()
            .and_then(|guard| guard.as_ref().map(|app| app.id().to_string()))
    } else {
        None
    };

    let mut guard = match inner.history.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    let Some(history) = guard.as_mut() else {
        // No store at all: nothing can be written, so nothing is acknowledged.
        // The queue keeps growing, which is the honest state — and `health_of`
        // reports the degraded note that explains it.
        return acknowledged;
    };

    let mut failure: Option<HistoryError> = None;
    for round in &timer.finished_rounds {
        let record = RoundRecord {
            session_id: round.session_id(),
            started_at_ms: started_at_for(&round.round_id),
            ended_at_ms: wall_now,
            focus_duration_ms: round.focus_elapsed_ms as i64,
            ended_by: round.ended_by,
            application: application.clone(),
            local_day: day.to_string(),
        };
        match history.record(&record) {
            // Committed, whether or not it was new. Both mean "the row is there".
            Ok(true) => {
                acknowledged.push(round.event_seq);
                inner.bump(|counters| counters.rounds_recorded += 1);
            }
            Ok(false) => {
                acknowledged.push(round.event_seq);
                inner.bump(|counters| counters.rounds_duplicate += 1);
            }
            Err(error) => {
                // Leave this round *and every later one* in the queue: writing
                // them out of order would not be wrong, but stopping here keeps
                // the retry order the same as the completion order, which makes
                // a log of a failing store readable.
                failure = Some(error);
                break;
            }
        }
    }
    drop(guard);

    if let Ok(mut note) = inner.history_note.lock() {
        *note = failure.map(|error| error.code().to_string());
    }
    acknowledged
}

fn health_of(inner: &Arc<Inner>, config: &AwarenessConfig) -> (Health, Option<String>) {
    if !config.enabled {
        return (Health::Disabled, None);
    }
    if let Some(note) = inner.settings_note.lock().ok().and_then(|g| g.clone()) {
        return (Health::Degraded, Some(note));
    }
    if let Some(note) = inner.history_note.lock().ok().and_then(|g| g.clone()) {
        return (Health::Degraded, Some(note));
    }
    if inner.latest.lock().map(|g| g.is_none()).unwrap_or(true) {
        return (Health::Degraded, Some("warming_up".to_string()));
    }
    (Health::Ok, None)
}

// --- clock helpers ----------------------------------------------------------

/// Wall clock, milliseconds since the Unix epoch. Allowed to jump.
pub fn default_wall_clock() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

/// Monotonic clock for ordering commands, matching the sampler's source.
pub fn default_monotonic_clock() -> u64 {
    #[cfg(windows)]
    {
        use super::Clock as _;
        super::SystemClock.monotonic_ms()
    }
    #[cfg(not(windows))]
    {
        use std::sync::OnceLock;
        use std::time::Instant;
        static ORIGIN: OnceLock<Instant> = OnceLock::new();
        ORIGIN.get_or_init(Instant::now).elapsed().as_millis() as u64
    }
}

/// One sample every two seconds in production.
///
/// The number is not arbitrary: `SceneConfig::max_sample_gap_seconds` is six, so
/// three missed polls are still credited and a fourth is not. Changing this
/// without changing that gap would either credit time the sampler did not
/// observe or start discarding ordinary samples.
pub const DEFAULT_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_secs(2);

/// The local day, from the same source the sampler uses.
pub fn default_local_day() -> String {
    use super::Clock as _;
    super::SystemClock.local_day()
}

fn new_stream_id() -> String {
    // Process id plus the start instant: unique enough to tell two runs apart,
    // and short enough to read in a log. Not a security boundary.
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{pid:x}-{:x}", nanos & 0xffff_ffff)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::service::test_lock;

    #[test]
    fn a_new_stream_id_differs_between_instances() {
        let first = new_stream_id();
        let second = new_stream_id();
        assert_ne!(first, second);
        assert!(first.contains('-'));
    }

    #[test]
    fn health_reports_disabled_without_a_code() {
        let inner = Arc::new(Inner {
            config: Mutex::new(AwarenessConfig {
                enabled: false,
                ..AwarenessConfig::default()
            }),
            latest: Mutex::new(None),
            pending_cues: Mutex::new(Vec::new()),
            counters: Mutex::new(AwarenessCounters::default()),
            config_generation: AtomicU64::new(0),
            local_day: Mutex::new(String::new()),
            settings_note: Mutex::new(None),
            history_note: Mutex::new(None),
            round_started_at_unix: Mutex::new(None),
            round_app: Mutex::new(None),
            history: Mutex::new(None),
            data_dir: std::env::temp_dir(),
            last_checkpoint: Mutex::new(None),
            stopped: AtomicBool::new(true),
        });
        let config = inner.config.lock().unwrap().clone();
        assert_eq!(health_of(&inner, &config), (Health::Disabled, None));
    }

    #[test]
    fn health_is_degraded_while_warming_up() {
        let inner = Arc::new(Inner {
            config: Mutex::new(AwarenessConfig::default()),
            latest: Mutex::new(None),
            pending_cues: Mutex::new(Vec::new()),
            counters: Mutex::new(AwarenessCounters::default()),
            config_generation: AtomicU64::new(0),
            local_day: Mutex::new(String::new()),
            settings_note: Mutex::new(None),
            history_note: Mutex::new(None),
            round_started_at_unix: Mutex::new(None),
            round_app: Mutex::new(None),
            history: Mutex::new(None),
            data_dir: std::env::temp_dir(),
            last_checkpoint: Mutex::new(None),
            stopped: AtomicBool::new(true),
        });
        let config = inner.config.lock().unwrap().clone();
        assert_eq!(
            health_of(&inner, &config),
            (Health::Degraded, Some("warming_up".to_string()))
        );
    }

    #[test]
    fn a_settings_note_degrades_health_before_a_missing_sample_does() {
        let inner = Arc::new(Inner {
            config: Mutex::new(AwarenessConfig::default()),
            latest: Mutex::new(None),
            pending_cues: Mutex::new(Vec::new()),
            counters: Mutex::new(AwarenessCounters::default()),
            config_generation: AtomicU64::new(0),
            local_day: Mutex::new(String::new()),
            settings_note: Mutex::new(Some("settings_recovered".to_string())),
            history_note: Mutex::new(None),
            round_started_at_unix: Mutex::new(None),
            round_app: Mutex::new(None),
            history: Mutex::new(None),
            data_dir: std::env::temp_dir(),
            last_checkpoint: Mutex::new(None),
            stopped: AtomicBool::new(true),
        });
        let config = inner.config.lock().unwrap().clone();
        // The recovered-settings note is the more actionable one.
        assert_eq!(
            health_of(&inner, &config),
            (Health::Degraded, Some("settings_recovered".to_string()))
        );
    }

    #[test]
    fn cues_are_bounded() {
        let inner = Inner {
            config: Mutex::new(AwarenessConfig::default()),
            latest: Mutex::new(None),
            pending_cues: Mutex::new(Vec::new()),
            counters: Mutex::new(AwarenessCounters::default()),
            config_generation: AtomicU64::new(0),
            local_day: Mutex::new(String::new()),
            settings_note: Mutex::new(None),
            history_note: Mutex::new(None),
            round_started_at_unix: Mutex::new(None),
            round_app: Mutex::new(None),
            history: Mutex::new(None),
            data_dir: std::env::temp_dir(),
            last_checkpoint: Mutex::new(None),
            stopped: AtomicBool::new(true),
        };
        for index in 0..40 {
            inner.push_cue(CompanionCue {
                id: format!("cue-{index}"),
                kind: "break_reminder".to_string(),
                message: "x".to_string(),
                round_id: None,
                at_unix_ms: index,
            });
        }
        let cues = inner.take_cues();
        assert_eq!(cues.len(), 16, "the queue must be bounded");
        assert_eq!(cues.last().unwrap().id, "cue-39", "the newest survive");
        assert!(inner.take_cues().is_empty(), "draining empties it");
    }

    #[test]
    fn a_command_is_a_value_not_a_state_carrier() {
        // The type has no snapshot field: nothing the WebView sends can describe
        // current state, so it cannot overwrite it either.
        let command = UiCommand::FinishRound;
        assert_eq!(format!("{command:?}"), "FinishRound");
    }

    // -----------------------------------------------------------------------
    // End to end through the command path.
    //
    // The panel's own acceptance script runs in a browser and therefore on the
    // TypeScript mock; these tests run the *real* engine the panel talks to —
    // `AwarenessState::send` on a sampler thread with a driven clock — so "the
    // backend reaches break_due after 45 minutes" is checked on both sides of
    // the IPC boundary, not just on the mock that imitates it.
    // -----------------------------------------------------------------------

    /// The sampler slot is process-wide (see `service::tests::serialised`), so
    /// these share its lock rather than inventing a second one.
    fn one_sampler() -> std::sync::MutexGuard<'static, ()> {
        test_lock()
    }

    /// A source that reports a study application at a timescale the sampler can
    /// actually step through.
    ///
    /// The scene layer only credits a gap it trusts, and "trusted" means under
    /// six seconds of *monotonic* time (see `SceneConfig::max_sample_gap_ms`),
    /// so each call advances two virtual seconds. Two rather than five because a
    /// break also advances on this clock: at five seconds a five-minute break is
    /// sixty samples, and a command queued from the test thread could miss the
    /// whole window. At two it is a hundred and fifty — long enough for the
    /// command to land, short enough that 45 virtual minutes still finishes in a
    /// couple of seconds of real time.
    const STEP_MS: u64 = 5_000;
    struct FastStudy {
        clock: super::super::MockClock,
        app: super::StudyApp,
        step_ms: u64,
        foreground: super::super::Foreground,
    }

    impl FastStudy {
        fn new(day: &str) -> Self {
            Self {
                clock: super::super::MockClock::at_midnight(day),
                app: super::StudyApp::VsCode,
                step_ms: STEP_MS,
                foreground: super::super::Foreground::Study(super::StudyApp::VsCode),
            }
        }

        fn set(&mut self, foreground: super::super::Foreground) {
            self.foreground = foreground;
        }
    }

    impl super::super::ContextSource for FastStudy {
        fn sample(&mut self) -> super::super::ContextSample {
            let mut sample =
                super::super::ContextSample::on(&self.clock, self.foreground.clone());
            sample.exe = self.app.exe_names().first().map(|name| (*name).to_string());
            self.clock.advance(self.step_ms);
            sample
        }
    }

    /// A state on a fresh temporary directory: a real settings file, a real
    /// SQLite database, a pinned wall clock and a monotonic clock we can read.
    ///
    /// The directory is `Box::leak`ed rather than deleted: a stopped sampler may
    /// still be finishing its last write when the test returns, and a
    /// `remove_dir_all` racing it would fail the test on a platform-dependent
    /// error that has nothing to do with the behaviour under test. The path is
    /// unique per call, so leaking it leaks nothing meaningful.
    fn harness(day: &str) -> AwarenessState {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "usagi-awareness-{day}-{}-{stamp}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("a temp directory");
        let dir: &'static std::path::Path = Box::leak(dir.into_boxed_path());

        let settings = SettingsStore::in_dir(dir);
        let config = AwarenessConfig::default();
        let state = AwarenessState::with_stores(settings, config, LoadOutcome::Defaults, dir);
        // A wall clock pinned to a fixed instant, so a round lands on the day the
        // test names whatever the local timezone of the machine running it.
        //
        // The monotonic clock is the *system* one because commands are stamped
        // with it and ordered against samples, which carry the source's clock —
        // and the source here is a virtual one running far ahead of any counter
        // starting at zero. Stamping a command with 0 would make the tracker see
        // it as arriving before the sample it follows and drop it as backwards.
        state
            .with_clocks(Box::new(|| 1_800_000_000_000), Box::new(default_monotonic_clock))
            .with_local_day(day)
            // 5 ms per sample instead of 2 s: the virtual clock already carries
            // the study time, so the wall-clock interval is only test latency.
            .with_poll_interval(std::time::Duration::from_millis(5))
    }

    /// Wait for `predicate` to hold, up to a generous bound. The sampler polls
    /// every 200 ms and a 45-minute round is thousands of samples, so this is
    /// measured in sampler throughput rather than in assertions.
    fn wait_until(
        state: &AwarenessState,
        what: &str,
        mut predicate: impl FnMut(&ContextSnapshot) -> bool,
    ) -> ContextSnapshot {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(90);
        while std::time::Instant::now() < deadline {
            let snapshot = state.snapshot();
            if predicate(&snapshot) {
                return snapshot;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!(
            "timed out waiting for {what}; last timer: {:?}",
            state.snapshot().timer
        );
    }

    #[test]
    fn a_round_reaches_break_due_after_the_configured_focus_time() {
        let _guard = one_sampler();
        let state = harness("2026-12-06");
        state.ensure_started_with(Box::new(FastStudy::new("2026-12-06")));

        let running = wait_until(&state, "a running round", |snapshot| {
            snapshot.timer.state == "running"
        });
        assert_eq!(running.timer.round_id.as_deref(), Some("round-1"));
        assert_eq!(running.timer.focus_target_ms, 45 * 60_000);

        let due = wait_until(&state, "break_due", |snapshot| {
            snapshot.timer.state == "break_due"
        });
        assert!(
            due.timer.focus_elapsed_ms >= 45 * 60_000,
            "the reminder fired at {} ms, before the target",
            due.timer.focus_elapsed_ms
        );
        assert_eq!(due.timer.focus_percent, 100, "the percentage is clamped");
        assert!(due.timer.pending_reminder.is_some(), "a reminder is offered");
        assert!(due.timer.can_accept_break && due.timer.can_snooze && due.timer.can_dismiss);
        state.stop();
    }

    #[test]
    fn snoozing_moves_the_reminder_by_five_minutes_of_study() {
        let _guard = one_sampler();
        let state = harness("2026-12-06");
        state.ensure_started_with(Box::new(FastStudy::new("2026-12-06")));
        let due = wait_until(&state, "break_due", |snapshot| {
            snapshot.timer.state == "break_due"
        });
        let first_reminder = due
            .timer
            .pending_reminder
            .as_ref()
            .map(|reminder| reminder.reminder_index)
            .unwrap_or(0);

        state.send(UiCommand::SnoozeBreak);
        let snoozed = wait_until(&state, "a snoozed round", |snapshot| {
            snapshot.timer.state == "running" && snapshot.timer.pending_reminder.is_none()
        });
        let until = snoozed
            .timer
            .until_reminder_ms
            .expect("a snoozed round still has a reminder ahead of it");
        assert!(
            (4 * 60_000..=5 * 60_000).contains(&until),
            "snooze should leave about five minutes, got {until} ms"
        );

        let second = wait_until(&state, "the second reminder", |snapshot| {
            snapshot.timer.state == "break_due"
        });
        let second_index = second
            .timer
            .pending_reminder
            .as_ref()
            .map(|reminder| reminder.reminder_index)
            .unwrap_or(0);
        assert_eq!(
            second_index,
            first_reminder + 1,
            "the reminder index counts asks, so a second ask is a different one"
        );
        assert_eq!(
            second.timer.round_id, due.timer.round_id,
            "snoozing must not start a new round"
        );
        state.stop();
    }

    #[test]
    fn accepting_a_break_counts_it_once_and_records_one_round() {
        let _guard = one_sampler();
        let state = harness("2026-12-06");
        state.ensure_started_with(Box::new(FastStudy::new("2026-12-06")));
        wait_until(&state, "break_due", |snapshot| {
            snapshot.timer.state == "break_due"
        });

        // Count the round the break belongs to, and its study time at the moment
        // the break starts. Watch: a break that runs its full length ends the
        // round and the study app immediately opens the next one, so the
        // interesting transition is only observable while it is happening or in
        // the database afterwards. `last_round` covers the transition; the
        // database covers the rest.
        let resting = {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            let mut found = None;
            while std::time::Instant::now() < deadline {
                state.send(UiCommand::AcceptBreak);
                std::thread::sleep(std::time::Duration::from_millis(10));
                let snapshot = state.snapshot();
                if snapshot.timer.state == "on_break" {
                    found = Some(snapshot);
                    break;
                }
                if snapshot.timer.completed_breaks > 0 {
                    // The break already ran out between two reads: that is a
                    // completion, and the last-round summary proves it.
                    break;
                }
            }
            found
        };

        let rounds_before = state.snapshot().stored_rounds;
        if let Some(resting) = resting {
            assert_eq!(resting.timer.break_total_ms, 5 * 60_000);
            let frozen = resting.timer.focus_elapsed_ms;
            for _ in 0..3 {
                let sample = state.snapshot();
                if sample.timer.state == "on_break" {
                    assert_eq!(
                        sample.timer.focus_elapsed_ms, frozen,
                        "a break must not credit study time"
                    );
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }

        // Let the break finish on its own.
        let finished = wait_until(&state, "a completed break", |snapshot| {
            snapshot.timer.completed_breaks >= 1
        });
        assert_eq!(
            finished.timer.completed_breaks, 1,
            "a break counts once, however many samples it took to notice"
        );

        // And it reached the store once. The break ends the round, so there is
        // exactly one more stored round than before, with the break-completed
        // reason — which is also the half of "no duplicate statistics" the
        // database enforces through its primary key.
        let stored = wait_until(&state, "the round reaching the database", |snapshot| {
            snapshot.stored_rounds > rounds_before
        });
        let day = state.snapshot().local_day.clone();
        let history = StudyHistory::open(super::super::default_history_path(state.data_dir()))
            .expect("the history file must open");
        let rounds = history.rounds_on(&day).unwrap_or_default();
        assert_eq!(
            rounds.iter().filter(|r| r.completed_reason == "break_completed").count(),
            1,
            "exactly one round must be stored as break-completed"
        );
        let stored_round = rounds
            .iter()
            .find(|r| r.completed_reason == "break_completed")
            .expect("the stored round");
        assert!(stored_round.focus_duration_ms > 0);
        assert_eq!(stored_round.application.as_deref(), Some("vscode"));
        assert!(stored.stored_rounds >= 1);
        state.stop();
    }

    #[test]
    fn a_finished_round_reaches_the_database_once() {
        let _guard = one_sampler();
        let state = harness("2026-12-06");
        state.ensure_started_with(Box::new(FastStudy::new("2026-12-06")));
        wait_until(&state, "a running round", |snapshot| {
            snapshot.timer.state == "running"
        });
        state.send(UiCommand::Pause);
        wait_until(&state, "a manual pause", |snapshot| {
            snapshot.timer.pause_reason.as_deref() == Some("manual_pause")
        });
        state.send(UiCommand::FinishRound);
        let finished = wait_until(&state, "a stored round", |snapshot| {
            snapshot.stored_rounds >= 1
        });
        assert_eq!(finished.stored_rounds, 1);

        // The file itself, not just the counter: reopen it and count.
        let path = super::super::default_history_path(state.data_dir());
        let reopened = StudyHistory::open(&path).expect("the history file must open");
        assert_eq!(reopened.count().unwrap(), 1);
        let rounds = reopened.rounds_on("2026-12-06").unwrap();
        assert_eq!(rounds.len(), 1);
        assert_eq!(rounds[0].completed_reason, "finished");
        assert!(rounds[0].focus_duration_ms > 0);

        // Nothing about the round mentions a window title: the schema has no
        // such column, and the stored application is the whitelist id.
        assert_eq!(rounds[0].application.as_deref(), Some("vscode"));
        state.stop();
    }

    #[test]
    fn a_manual_pause_is_released_only_by_resume() {
        let _guard = one_sampler();
        let state = harness("2026-12-06");
        state.ensure_started_with(Box::new(FastStudy::new("2026-12-06")));
        wait_until(&state, "a running round", |snapshot| {
            snapshot.timer.state == "running"
        });
        state.send(UiCommand::Pause);
        let paused = wait_until(&state, "a manual pause", |snapshot| {
            snapshot.timer.state == "paused"
        });
        // `resume` is the only door: the environment is still a study app, so an
        // environmental resume would contradict the user.
        assert!(paused.timer.can_resume);
        let frozen = paused.timer.focus_elapsed_ms;
        std::thread::sleep(std::time::Duration::from_millis(400));
        assert_eq!(
            state.snapshot().timer.focus_elapsed_ms,
            frozen,
            "a manual pause must stop the study clock"
        );
        state.send(UiCommand::Resume);
        wait_until(&state, "a resumed round", |snapshot| {
            snapshot.timer.state == "running" && snapshot.timer.pause_reason.is_none()
        });
        state.stop();
    }

    #[test]
    fn a_config_change_does_not_disturb_the_running_round() {
        let _guard = one_sampler();
        let state = harness("2026-12-06");
        state.ensure_started_with(Box::new(FastStudy::new("2026-12-06")));
        let running = wait_until(&state, "a running round", |snapshot| {
            snapshot.timer.state == "running"
        });
        let elapsed = running.timer.focus_elapsed_ms;

        let mut config = state.config();
        config.focus_minutes = 15;
        let outcome = state.send(UiCommand::SetConfig(config));
        assert!(outcome.ok, "15 minutes is inside the limits");
        assert_eq!(state.config().focus_minutes, 15);

        // The round in flight keeps the target it started with; the change takes
        // effect on the next one. Re-arming a round in progress would either
        // re-raise a reminder the user already dismissed or silently keep the old
        // one — both worse than "this round is what it is".
        let after = state.snapshot();
        assert_eq!(after.timer.focus_target_ms, 45 * 60_000);
        assert_eq!(after.timer.focus_elapsed_ms >= elapsed, true);
        state.stop();
    }
}
