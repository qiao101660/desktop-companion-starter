//! Study rounds: how much of a round has actually been studied, and when to
//! suggest a break.
//!
//! ## What this layer decides, and what it refuses to decide
//!
//! It decides **time**: how much of the current round has counted, whether the
//! 45-minute mark has been reached, how much of a break is left.
//!
//! It does not decide *anything* about the world. No foreground window, no
//! process id, no idle counter, no fullscreen rectangle, no session state. Those
//! belong to the sensing layers, which hand over one number — how many
//! milliseconds this sample may credit — plus a pause/resume signal. Keeping the
//! dependency one-directional is what lets every boundary here be tested on a
//! mock clock: a reducer that queried the OS could not be walked to 44:58 in a
//! millisecond.
//!
//! ## Why the boundary is where it is
//!
//! ```text
//! SceneVerdict ──accruable_ms()──▶ StudyTracker::observe(TrackerInput)
//!                                      │
//!                                      ▼
//!                                 TrackerSnapshot { state, focus_elapsed, ... }
//! ```
//!
//! The classifier already knows that a debounce period must not be credited, that
//! a whitelist switch discounts its own interval, that a self-window visit counts
//! nothing, and that a six-second gap is unobserved. All of that is expressed by
//! `accruable_ms()` being zero. This layer therefore never re-derives it, and the
//! two layers cannot disagree about the same sample.

use serde::{Deserialize, Serialize};

use super::scene::{ForegroundStability, Scene, SceneReason, SceneVerdict};

/// The five states a round can be in.
///
/// Five, and not more: `rest`, `dnd`, `leisure` and the rest are *companion*
/// modes. A round that is blocked by an environmental condition is `paused` with
/// a reason, not a new state — otherwise every new environment rule would add a
/// state and every consumer would need updating.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimerState {
    /// No round in progress.
    Stopped,
    /// A round is accruing credit.
    Running,
    /// A round exists but nothing accrues right now.
    Paused,
    /// The target was reached and a reminder is outstanding (or was shown).
    BreakDue,
    /// The user accepted a break; the break clock is running.
    OnBreak,
}

impl TimerState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Running => "running",
            Self::Paused => "paused",
            Self::BreakDue => "break_due",
            Self::OnBreak => "on_break",
        }
    }

    /// Whether a round exists at all, paused or not.
    pub fn has_round(self) -> bool {
        !matches!(self, Self::Stopped)
    }

    /// Whether study time may accrue in this state.
    ///
    /// `BreakDue` is included on purpose: reaching the target does not lock the
    /// user out, and the acceptance criteria require study to keep counting
    /// after 45 minutes so that a later reminder can be measured from it.
    pub fn accepts_study_credit(self) -> bool {
        matches!(self, Self::Running | Self::BreakDue)
    }
}

/// Why a round is paused.
///
/// Kept explicit because the two families behave differently on recovery: an
/// environmental pause may lift itself once the environment is good again, while
/// a manual pause may only be lifted by the user. Collapsing them into one
/// "paused" flag is the mistake this enum exists to prevent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PauseReason {
    /// The scene stopped qualifying: another app in front, debounce not met.
    ContextIneligible,
    /// The user pressed pause.
    ManualPause,
    /// The session locked.
    SessionLocked,
    /// The machine suspended.
    SystemSuspended,
    /// A fullscreen window took over.
    FullscreenDnd,
    /// The sensor could not answer, or the sample gap was unobservable.
    Unavailable,
}

impl PauseReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ContextIneligible => "context_ineligible",
            Self::ManualPause => "manual_pause",
            Self::SessionLocked => "session_locked",
            Self::SystemSuspended => "system_suspended",
            Self::FullscreenDnd => "fullscreen_dnd",
            Self::Unavailable => "unavailable",
        }
    }

    /// Whether recovering the environment alone may lift this pause.
    ///
    /// `ManualPause` is the only one that says no: the user asked for it, so the
    /// user takes it back. Everything else is a condition that can end on its own.
    pub fn clears_automatically(self) -> bool {
        !matches!(self, Self::ManualPause)
    }
}

/// Whether a round may open on its own.
///
/// A round that the user finished by hand must not come back the instant the
/// next sample lands — the IDE is still in front, nothing has changed, and a new
/// round appearing one second later reads as "the button did nothing". This gate
/// is the memory of that decision.
///
/// Plan §5.4 states it as: the same study application staying in front does not
/// open a new round; only a manual start, or leaving the study context and
/// coming back, does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestartGate {
    /// No round was finished by hand, so study credit may open one directly.
    Open,
    /// A round was finished by hand. The gate stays shut until either
    /// `StartRound` arrives or the classifier confirms a stable departure from
    /// study and a stable return.
    AwaitingDeparture,
}

impl RestartGate {
    pub fn is_open(self) -> bool {
        matches!(self, Self::Open)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::AwaitingDeparture => "awaiting_departure",
        }
    }
}

/// Why a round ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoundEnd {
    /// The user ended it.
    Finished,
    /// The break ran out.
    BreakCompleted,
    /// The user skipped the remainder of the break.
    BreakSkipped,
    /// The process ended before the round did. Written on the next launch from
    /// the active-round checkpoint, never emitted by a running tracker.
    Interrupted,
}

/// Something the UI should say exactly once.
///
/// Each reminder carries a round id as well as its own id, so a stale cue from a
/// previous round cannot be played against the current one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TimerCue {
    /// The target was reached. `reminder_index` distinguishes the first
    /// reminder of a round from the ones requested by snoozing.
    BreakDue {
        round_id: String,
        reminder_index: u32,
        reminder_id: String,
        focus_elapsed_ms: u64,
    },
    /// The break is over.
    BreakFinished {
        round_id: String,
        reminder_id: String,
        break_elapsed_ms: u64,
    },
}

impl TimerCue {
    pub fn reminder_id(&self) -> &str {
        match self {
            Self::BreakDue { reminder_id, .. } | Self::BreakFinished { reminder_id, .. } => {
                reminder_id
            }
        }
    }

    pub fn round_id(&self) -> &str {
        match self {
            Self::BreakDue { round_id, .. } | Self::BreakFinished { round_id, .. } => round_id,
        }
    }
}

/// Tunables for the timing layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrackerConfig {
    /// Effective study time that constitutes one round.
    pub focus_seconds: u64,
    /// Length of a break once the user accepts one.
    pub break_seconds: u64,
    /// Extra effective study time a snooze asks for.
    pub snooze_seconds: u64,
}

impl Default for TrackerConfig {
    fn default() -> Self {
        // The product defaults from the plan: 45 / 5 / 5.
        Self {
            focus_seconds: 45 * 60,
            break_seconds: 5 * 60,
            snooze_seconds: 5 * 60,
        }
    }
}

impl TrackerConfig {
    pub fn focus_ms(&self) -> u64 {
        self.focus_seconds.saturating_mul(1_000)
    }

    pub fn break_ms(&self) -> u64 {
        self.break_seconds.saturating_mul(1_000)
    }

    pub fn snooze_ms(&self) -> u64 {
        self.snooze_seconds.saturating_mul(1_000)
    }
}

/// What the tracker receives on each tick.
///
/// Deliberately a plain value rather than a call back into the sensor: a test can
/// construct any sequence of these without a Windows desktop, an IDE, or a clock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackerInput {
    pub at_ms: u64,
    /// The only time quantity the sensing layer emits.
    pub accruable_ms: u64,
    /// The scene, used only to name a pause reason. Never used to derive time.
    pub scene: Scene,
    pub reason: SceneReason,
    /// True when this sample closed an unobservable gap.
    pub gap_trusted: bool,
    /// How settled the foreground is, as judged by the classifier.
    ///
    /// This is the whole of what the restart gate needs, and the reason the
    /// tracker no longer counts samples of its own: `scene`, `reason` and
    /// `stable` cannot tell "the user went to a browser" from "an IDE is still
    /// arriving", because `stable` describes the *study application* only. The
    /// classifier runs the debounce, so the classifier answers the question.
    pub foreground_stability: ForegroundStability,
}

impl TrackerInput {
    /// Build the input from a verdict, copying nothing that is not needed.
    pub fn from_verdict(verdict: &SceneVerdict) -> Self {
        Self {
            at_ms: verdict.at_ms,
            accruable_ms: verdict.accruable_ms(),
            scene: verdict.scene,
            reason: verdict.reason,
            gap_trusted: verdict.gap_trusted,
            foreground_stability: verdict.foreground_stability,
        }
    }

    /// The pause reason this scene implies, if it implies one.
    ///
    /// A `study` scene yields `None`: nothing is blocking, the sample simply may
    /// or may not be creditable depending on where it falls in the debounce.
    fn pause_reason(&self) -> Option<PauseReason> {
        match self.scene {
            Scene::Study => None,
            Scene::Idle | Scene::Rest => Some(PauseReason::ContextIneligible),
            Scene::Dnd => Some(PauseReason::FullscreenDnd),
            Scene::Paused => {
                // The classifier folds lock, suspend and disconnect into one
                // scene; the reason tells them apart, and the distinction is
                // what the panel shows.
                if self.reason == SceneReason::StaleSample {
                    Some(PauseReason::Unavailable)
                } else {
                    Some(PauseReason::SessionLocked)
                }
            }
            Scene::Unavailable => Some(PauseReason::Unavailable),
        }
    }

}

/// What the UI reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackerSnapshot {
    pub state: TimerState,
    pub round_id: Option<String>,
    pub pause_reason: Option<PauseReason>,
    /// Effective study time in the current round.
    pub focus_elapsed_ms: u64,
    pub focus_target_ms: u64,
    /// Study time that must be reached for the next reminder, when one is armed.
    pub next_reminder_at_focus_ms: Option<u64>,
    /// Remaining break time, when on a break.
    pub break_remaining_ms: Option<u64>,
    /// The reminder the user has not answered yet, if any.
    pub pending_reminder: Option<TimerCue>,
    /// Study rounds ended so far, by any of the three ways a round can end.
    pub completed_sessions: u32,
    /// Breaks that ran their full length. A skipped break is not counted here.
    pub completed_breaks: u32,
    /// Whether automatic rounds may open. `AwaitingDeparture` after a manual
    /// finish; see [`RestartGate`].
    pub restart_gate: RestartGate,
    /// Set when a round ended, cleared on the next round. Lets the UI show the
    /// summary of what just finished without keeping its own copy.
    ///
    /// Display only. It can be `None` while [`Self::finished_rounds`] is not
    /// empty; that is the normal state of the tick right after a round ended,
    /// when a new round has already started crediting.
    pub last_round: Option<FinishedRound>,
    /// Rounds that ended and whose history row is not committed yet.
    ///
    /// Kept separate from `last_round` so that persistence never depends on a
    /// value whose lifetime is tuned for the panel. Ordered oldest first.
    pub finished_rounds: Vec<FinishedRound>,
}

/// The summary of a round that ended.
///
/// Produced by the tracker in two independent roles, which share this shape but
/// not their lifetime:
///
/// * the *display summary* (`TrackerSnapshot::last_round`) is thrown away as
///   soon as a new round starts producing credit, so the panel stops showing
///   the finished round;
/// * a *completion event* (`TrackerSnapshot::finished_rounds`) is a record the
///   service still owes the database. It is never dropped by the tracker — only
///   an explicit acknowledgement removes it — so a slow or failed write cannot
///   lose it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FinishedRound {
    pub round_id: String,
    pub focus_elapsed_ms: u64,
    pub ended_by: RoundEnd,
    /// A value that stays the same for every retry of this event and differs
    /// from every other event, in this process and in any later one.
    ///
    /// This is what the history row is keyed on. `round_id` is a per-process
    /// counter (`round-1`, `round-2`, …) so on its own it would collide across
    /// restarts; `event_seq` comes from a counter the tracker is handed at
    /// construction and that the store seeds from its own `meta` table.
    pub event_seq: u64,
}

impl FinishedRound {
    /// The id the history row is stored under.
    ///
    /// Both halves are stable: `round_id` names the round for a human reading
    /// the database, `event_seq` makes it unique across launches.
    pub fn session_id(&self) -> String {
        format!("{}-e{}", self.round_id, self.event_seq)
    }
}

/// A command from the UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackerCommand {
    /// Start a round explicitly.
    StartRound,
    /// Pause. Only a `Resume` can undo it.
    Pause,
    /// Undo a manual pause. Does nothing when the pause came from the
    /// environment: that one lifts on its own.
    Resume,
    /// Accept the outstanding break reminder.
    AcceptBreak,
    /// Ask for another reminder after five more minutes of effective study.
    SnoozeBreak,
    /// Stop reminding in this round.
    DismissBreak,
    /// End the round from the panel.
    FinishRound,
    /// End the break early and finish the round.
    SkipBreak,
    /// Debug-only time compression used by the native IPC acceptance run.
    /// It moves the current round to its configured target and lets the real
    /// reminder path raise the cue; it never fabricates a snapshot.
    DebugForceBreakDue,
    /// Forget every completion event that has not been written yet.
    ///
    /// Only "clear the study log" sends this. The user asked for an empty log,
    /// so a round that was still queued would otherwise be written on the next
    /// tick and quietly bring a slice of the old total back.
    DiscardPendingRounds,
}

/// The study clock.
///
/// One instance owns at most one round. Everything is derived from explicit
/// inputs, so the whole type is deterministic and testable without a clock.
pub struct StudyTracker {
    config: TrackerConfig,
    state: TimerState,
    round_id: Option<String>,
    /// Monotonic value for the next round id. A counter, not a random value, so
    /// a test can predict ids and a log can be read in order.
    next_round_serial: u64,
    focus_elapsed_ms: u64,
    pause_reason: Option<PauseReason>,
    /// Study time at which the next reminder fires, when one is armed.
    next_reminder_at_focus_ms: Option<u64>,
    /// Reminders already emitted in this round. Bounded: `dismiss_break` stops
    /// new ones, and snoozing increments the index.
    reminders_emitted: u32,
    /// Set once `dismiss_break` is called: the round stays quiet from then on.
    reminders_dismissed: bool,
    /// Break bookkeeping.
    break_elapsed_ms: u64,
    break_started_at_ms: Option<u64>,
    break_last_at_ms: Option<u64>,
    pending_reminder: Option<TimerCue>,
    /// Study rounds the user brought to an end. A round counts once, no matter
    /// how many times `FinishRound` is pressed while there is nothing to finish.
    completed_sessions: u32,
    /// Breaks that ran their full length. A break cut short is not a completed
    /// break: that is `RoundEnd::BreakSkipped`.
    completed_breaks: u32,
    /// Set when a round ended, cleared when a new round starts producing credit.
    /// This is the *display* channel only. Nothing that has to be persisted reads
    /// it: a new round may begin in the same tick that ended the previous one, and
    /// a consumer of the display summary would then miss that round entirely.
    last_round: Option<FinishedRound>,
    /// Rounds that ended and have not been acknowledged yet.
    ///
    /// A queue, not a single slot: two rounds can complete before the writer
    /// gets a turn (a `FinishRound` command and a break that ran out on the very
    /// next sample), and a single slot would silently keep only the last one.
    /// Entries leave the queue for exactly one reason — [`Self::acknowledge`],
    /// which the caller invokes after the row is committed. Nothing in
    /// `begin_round`, `finish_round`, `observe` or `snapshot` removes them, so a
    /// new round starting can never discard what an old one still owes.
    pending_rounds: Vec<FinishedRound>,
    /// Source of [`FinishedRound::event_seq`]. Seeded from the history store's
    /// persisted serial so a value handed out by this process can never equal
    /// one handed out by a previous one.
    next_event_seq: u64,
    /// Whether automatic rounds may open. See [`RestartGate`].
    gate: RestartGate,
    /// Set once the classifier has confirmed a stable non-study foreground since
    /// the gate shut. A stable return is only then a *return*; without this a
    /// gate that never saw the user leave would open on the first stray sample.
    ///
    /// This is a fact the classifier reports, not a count this layer keeps — see
    /// [`TrackerInput::foreground_stability`] for why the distinction matters.
    departed: bool,
    // --- guards against double-counting and time travel -------------------
    /// The timestamp of the last sample that contributed credit.
    last_credit_at_ms: Option<u64>,
    /// The timestamp of the last sample seen, credited or not.
    last_seen_at_ms: Option<u64>,
}

impl StudyTracker {
    pub fn new(config: TrackerConfig) -> Self {
        Self::with_event_serial(config, 1)
    }

    /// Build a tracker whose completion events start numbering at `first_event_seq`.
    ///
    /// The service passes the history store's persisted serial here. A tracker
    /// built by `new` starts at one, which is right for a test and for a run with
    /// persistence disabled; a real launch must pass the store's value, or the
    /// first round of this launch would reuse the id of one from a previous one.
    pub fn with_event_serial(config: TrackerConfig, first_event_seq: u64) -> Self {
        Self {
            config,
            state: TimerState::Stopped,
            round_id: None,
            next_round_serial: 1,
            focus_elapsed_ms: 0,
            pause_reason: None,
            next_reminder_at_focus_ms: None,
            reminders_emitted: 0,
            reminders_dismissed: false,
            break_elapsed_ms: 0,
            break_started_at_ms: None,
            break_last_at_ms: None,
            pending_reminder: None,
            completed_sessions: 0,
            completed_breaks: 0,
            last_round: None,
            pending_rounds: Vec::new(),
            next_event_seq: first_event_seq.max(1),
            gate: RestartGate::Open,
            departed: false,
            last_credit_at_ms: None,
            last_seen_at_ms: None,
        }
    }

    pub fn state(&self) -> TimerState {
        self.state
    }

    pub fn round_id(&self) -> Option<&str> {
        self.round_id.as_deref()
    }

    pub fn focus_elapsed_ms(&self) -> u64 {
        self.focus_elapsed_ms
    }

    pub fn pause_reason(&self) -> Option<PauseReason> {
        self.pause_reason
    }

    /// The single entry point for "time has passed".
    ///
    /// Returns any cue that became due on this tick. At most one is returned per
    /// tick: a reminder and a break completion cannot both be true here, because
    /// a break only starts after the reminder was answered.
    pub fn observe(&mut self, input: TrackerInput) -> Option<TimerCue> {
        // --- clock sanity -------------------------------------------------
        // A backwards clock credits nothing. A gap the classifier did not trust
        // credits nothing either, but it still may change state: an untrusted
        // sample is exactly what a resume looks like.
        let backwards = matches!(self.last_seen_at_ms, Some(previous) if input.at_ms < previous);

        let state_before = self.state;
        self.last_seen_at_ms = Some(input.at_ms);

        if self.state == TimerState::OnBreak {
            return self.tick_break(&input, backwards);
        }

        // --- study credit -------------------------------------------------
        let credit = if backwards { 0 } else { input.accruable_ms };

        // The environmental pause is lifted *before* crediting, not after.
        // The sample that ends a pause is the first one the classifier trusts
        // again, so it carries a whole interval of study; because `Paused`
        // does not accept credit, resolving the pause afterwards would drop
        // exactly that interval and leave every resume one second short.
        if input.pause_reason().is_none()
            && self.state == TimerState::Paused
            && self
                .pause_reason
                .is_some_and(|reason| reason.clears_automatically())
        {
            self.state = TimerState::Running;
            self.pause_reason = None;
        }

        // --- the restart gate ---------------------------------------------
        // Advanced *before* crediting, so the sample that is itself a confirmed
        // return both opens the gate and opens the round. Doing it afterwards
        // would have that sample fall through `ensure_round` with the gate still
        // shut, costing one extra second of silence on every return.
        self.advance_gate(&input);

        if credit > 0 {
            self.ensure_round(input.at_ms);
            // Guard against the same interval arriving twice. The classifier
            // reports the gap since the previous sample, so a repeated timestamp
            // would otherwise add the same interval again.
            let duplicate = matches!(self.last_credit_at_ms, Some(previous) if input.at_ms <= previous);
            if !duplicate && self.state.accepts_study_credit() {
                self.focus_elapsed_ms = self.focus_elapsed_ms.saturating_add(credit);
                self.last_credit_at_ms = Some(input.at_ms);
                // Clear the *display* summary only. Doing it here — on the first
                // sample that credits a round, rather than when the round opened —
                // keeps the finished round readable through the tick that ended it
                // and through any empty round opened in that same tick.
                //
                // This line no longer has anything to do with persistence: the
                // round that just ended is already in `pending_rounds`, which
                // nothing on this path touches. That separation is what makes the
                // "same tick ends one round and starts the next" case correct by
                // construction instead of by a flag that has to be reset in the
                // right order.
                self.last_round = None;
            }
        }

        // --- pause --------------------------------------------------------
        // Only the pause side is left: resume already happened above.
        if let Some(reason) = input.pause_reason() {
            if self.state.has_round() && self.state != TimerState::OnBreak {
                // A manual pause outranks an environmental one: whatever the
                // environment does, the user's pause stays in force.
                if self.pause_reason != Some(PauseReason::ManualPause) {
                    self.pause_reason = Some(reason);
                    self.state = TimerState::Paused;
                }
            }
        } else if credit > 0 && self.state == TimerState::Running {
            // Nothing to do: the credit block above is the one place that decides
            // whether the previous round's display summary may be dropped.
        }

        // A round only exists if it has been started or if study was credited.
        if !self.state.has_round() {
            return None;
        }

        // --- the reminder ------------------------------------------------
        self.maybe_raise_reminder(state_before)
    }

    fn tick_break(&mut self, input: &TrackerInput, backwards: bool) -> Option<TimerCue> {
        // A break runs on wall time, not on study credit: the user is resting,
        // so demanding input would defeat the purpose. Lock, suspend, a manual
        // pause or an unobservable gap freezes it instead.
        let frozen = backwards
            || !input.gap_trusted
            || matches!(
                input.pause_reason(),
                Some(PauseReason::SessionLocked)
                    | Some(PauseReason::SystemSuspended)
                    | Some(PauseReason::Unavailable)
                    | Some(PauseReason::ManualPause)
            );

        let Some(previous) = self.break_last_at_ms else {
            self.break_last_at_ms = Some(input.at_ms);
            return None;
        };

        if !frozen {
            self.break_elapsed_ms = self
                .break_elapsed_ms
                .saturating_add(input.at_ms.saturating_sub(previous));
        }
        self.break_last_at_ms = Some(input.at_ms);

        // Fullscreen DND deliberately does not appear above: it suppresses the
        // notification, it does not spend the break. A break that ends while a
        // fullscreen app is in front still ends; only the bubble waits.

        if self.break_elapsed_ms < self.config.break_ms() {
            return None;
        }

        let round_id = self.round_id.clone().unwrap_or_default();
        let reminder_id = format!("{round_id}#break-finished");
        let cue = TimerCue::BreakFinished {
            round_id,
            reminder_id,
            break_elapsed_ms: self.break_elapsed_ms,
        };
        self.finish_round(RoundEnd::BreakCompleted);
        Some(cue)
    }

    /// Raise a reminder if the threshold was crossed on this tick.
    fn maybe_raise_reminder(&mut self, state_before: TimerState) -> Option<TimerCue> {
        if self.reminders_dismissed || self.pending_reminder.is_some() {
            return None;
        }
        // A paused round does not remind: the user is elsewhere.
        if self.state != TimerState::Running && self.state != TimerState::BreakDue {
            return None;
        }
        let Some(threshold) = self.next_reminder_at_focus_ms else {
            return None;
        };
        if self.focus_elapsed_ms < threshold {
            return None;
        }
        // `next_reminder_at_focus_ms` is cleared below whenever a reminder is
        // raised, and only `SnoozeBreak` ever sets it again. That single fact is
        // what makes "one reminder per threshold" true: there is no path that
        // can raise a second reminder without a command having re-armed it.
        let _ = state_before;

        self.reminders_emitted += 1;
        let round_id = self.round_id.clone().unwrap_or_default();
        let reminder_id = format!("{round_id}#reminder-{}", self.reminders_emitted);
        let cue = TimerCue::BreakDue {
            round_id,
            reminder_index: self.reminders_emitted,
            reminder_id,
            focus_elapsed_ms: self.focus_elapsed_ms,
        };
        self.state = TimerState::BreakDue;
        self.next_reminder_at_focus_ms = None;
        self.pending_reminder = Some(cue.clone());
        Some(cue)
    }

    /// Apply a command from the UI.
    pub fn command(&mut self, command: TrackerCommand, at_ms: u64) -> Option<TimerCue> {
        match command {
            TrackerCommand::StartRound => {
                if self.state == TimerState::Stopped || self.state == TimerState::OnBreak {
                    if self.state == TimerState::OnBreak {
                        self.finish_round(RoundEnd::BreakSkipped);
                    }
                    // An explicit start always wins: it is the user saying "I am
                    // studying now", which is the whole point of the gate having
                    // an escape hatch.
                    self.open_gate();
                    self.begin_round(at_ms);
                }
                None
            }
            TrackerCommand::Pause => {
                if self.state == TimerState::Running || self.state == TimerState::BreakDue {
                    self.state = TimerState::Paused;
                    self.pause_reason = Some(PauseReason::ManualPause);
                } else if self.state == TimerState::OnBreak {
                    // A manual pause during a break freezes the break, so the
                    // break clock has to wait for the same resume.
                    self.pause_reason = Some(PauseReason::ManualPause);
                }
                None
            }
            TrackerCommand::Resume => {
                // Only ever lifts a manual pause. Resuming a round whose
                // environment is still bad would credit time nobody spent.
                if self.pause_reason == Some(PauseReason::ManualPause) {
                    self.pause_reason = None;
                    if self.state == TimerState::Paused {
                        self.state = if self.focus_elapsed_ms >= self.config.focus_ms()
                            && self.next_reminder_at_focus_ms.is_none()
                            && self.pending_reminder.is_some()
                        {
                            TimerState::BreakDue
                        } else {
                            TimerState::Running
                        };
                    }
                }
                None
            }
            TrackerCommand::AcceptBreak => {
                if self.pending_reminder.is_some() || self.state == TimerState::BreakDue {
                    self.pending_reminder = None;
                    self.state = TimerState::OnBreak;
                    self.pause_reason = None;
                    self.break_elapsed_ms = 0;
                    self.break_started_at_ms = Some(at_ms);
                    self.break_last_at_ms = Some(at_ms);
                }
                None
            }
            TrackerCommand::SnoozeBreak => {
                if self.pending_reminder.is_some() || self.state == TimerState::BreakDue {
                    self.pending_reminder = None;
                    // Measured from effective study time, not from the wall
                    // clock: five more minutes of *study*, whenever they happen.
                    self.next_reminder_at_focus_ms =
                        Some(self.focus_elapsed_ms.saturating_add(self.config.snooze_ms()));
                    self.state = TimerState::Running;
                }
                None
            }
            TrackerCommand::DismissBreak => {
                if self.pending_reminder.is_some() || self.state == TimerState::BreakDue {
                    self.pending_reminder = None;
                    self.reminders_dismissed = true;
                    self.next_reminder_at_focus_ms = None;
                    self.state = TimerState::Running;
                }
                None
            }
            TrackerCommand::FinishRound => {
                if self.state.has_round() {
                    if self.state == TimerState::OnBreak {
                        self.finish_round(RoundEnd::BreakSkipped);
                    } else {
                        self.finish_round(RoundEnd::Finished);
                    }
                }
                None
            }
            TrackerCommand::SkipBreak => {
                if self.state == TimerState::OnBreak {
                    self.finish_round(RoundEnd::BreakSkipped);
                }
                None
            }
            TrackerCommand::DiscardPendingRounds => {
                // The display summary is not touched: the panel is still showing
                // the round the user just finished, and that is correct. Only
                // the unwritten rows go, because the log they belong to was
                // emptied on purpose.
                self.pending_rounds.clear();
                None
            }
            TrackerCommand::DebugForceBreakDue => {
                if self.state.has_round() && self.state != TimerState::OnBreak {
                    self.focus_elapsed_ms = self.focus_elapsed_ms.max(self.config.focus_ms());
                    self.next_reminder_at_focus_ms = Some(self.config.focus_ms());
                    self.reminders_dismissed = false;
                    return self.maybe_raise_reminder(self.state);
                }
                None
            }
        }
    }

    /// Ask the tracker to report a terminal session state.
    ///
    /// Carried separately from the scene because the sensing layer already folds
    /// it in; this exists so a caller with no scene (a test, or a future IPC
    /// path) can still pause correctly.
    pub fn pause_for(&mut self, reason: PauseReason) {
        if self.state.has_round() && self.state != TimerState::OnBreak {
            if self.pause_reason != Some(PauseReason::ManualPause) {
                self.pause_reason = Some(reason);
                self.state = TimerState::Paused;
            }
        }
    }

    pub fn snapshot(&self) -> TrackerSnapshot {
        TrackerSnapshot {
            state: self.state,
            round_id: self.round_id.clone(),
            pause_reason: self.pause_reason,
            focus_elapsed_ms: self.focus_elapsed_ms,
            focus_target_ms: self.config.focus_ms(),
            next_reminder_at_focus_ms: self.next_reminder_at_focus_ms,
            break_remaining_ms: if self.state == TimerState::OnBreak {
                Some(self.config.break_ms().saturating_sub(self.break_elapsed_ms))
            } else {
                None
            },
            pending_reminder: self.pending_reminder.clone(),
            completed_sessions: self.completed_sessions,
            completed_breaks: self.completed_breaks,
            restart_gate: self.gate,
            last_round: self.last_round.clone(),
            finished_rounds: self.pending_rounds.clone(),
        }
    }

    /// Rounds that ended and whose row is not in the database yet.
    ///
    /// The service reads this every tick and tries to write each entry; on
    /// success it calls [`Self::acknowledge`] with the same `event_seq`. An entry
    /// that failed stays here and is retried on the next tick, which is the whole
    /// point of the queue.
    pub fn finished_rounds(&self) -> &[FinishedRound] {
        &self.pending_rounds
    }

    /// Mark one completion event as durable.
    ///
    /// Called only after the row committed. Idempotent, and tolerant of an id it
    /// does not know (a double acknowledgement, or a clear-history that emptied
    /// the queue first), because a writer that acknowledged twice must not be
    /// able to panic a sampler thread.
    pub fn acknowledge(&mut self, event_seq: u64) -> bool {
        let before = self.pending_rounds.len();
        self.pending_rounds.retain(|round| round.event_seq != event_seq);
        self.pending_rounds.len() != before
    }

    /// Drop every unacknowledged completion event.
    ///
    /// Only "clear the study log" uses this: the user asked for the log to be
    /// emptied, so rounds that were still waiting to be written must not
    /// resurrect themselves afterwards. Returns what was dropped, so the caller
    /// can report how much it discarded.
    pub fn discard_pending(&mut self) -> Vec<FinishedRound> {
        std::mem::take(&mut self.pending_rounds)
    }

    pub fn config(&self) -> TrackerConfig {
        self.config
    }

    fn ensure_round(&mut self, at_ms: u64) {
        // The gate is checked here rather than at every call site, so nothing
        // can open a round without passing it.
        if self.state == TimerState::Stopped && self.gate.is_open() {
            self.begin_round(at_ms);
        }
    }

    /// Move the restart gate one sample forward.
    ///
    /// The gate is a two-fact machine and nothing more: the classifier says the
    /// foreground was stably something other than a study app (a departure), and
    /// later says it is stably a study app again (a return). Both facts arrive
    /// already debounced, so this is not a place to count samples — see
    /// [`TrackerInput::foreground_stability`].
    ///
    /// The asymmetry is deliberate: a departure is *remembered*, while a return
    /// only matters once one has been seen. Without the memory, an ambiguous
    /// stretch (our own window, a lock, a stale sample) followed by a study
    /// sample would look like a return from a trip that never happened, and the
    /// gate would open on the first stray `StableStudy` after a manual finish —
    /// which is the bug this whole mechanism exists to prevent.
    fn advance_gate(&mut self, input: &TrackerInput) {
        if self.gate.is_open() {
            // Nothing to clear; keep the memory empty so a later manual finish
            // starts from a clean slate.
            self.departed = false;
            return;
        }

        if !input.gap_trusted {
            // A sample across an unobservable gap proves nothing either way.
            return;
        }

        match input.foreground_stability {
            // A known non-study application, held past the debounce. The one
            // fact that clears the gate.
            ForegroundStability::StableOther => {
                self.departed = true;
            }
            // Back in a study app, and the classifier is sure. Only a *return*
            // if a departure was seen first.
            ForegroundStability::StableStudy(_) => {
                if self.departed {
                    self.open_gate();
                }
            }
            // Everything else — a debounce in progress on either side, our own
            // window, a locked session, an unreadable foreground — is silence.
            // It neither proves departure nor cancels one already proven.
            ForegroundStability::CandidateStudy(_)
            | ForegroundStability::CandidateOther
            | ForegroundStability::SelfWindowRetained
            | ForegroundStability::SelfWindowExpired
            | ForegroundStability::Unknown
            | ForegroundStability::SessionInactive => {}
        }
    }

    fn open_gate(&mut self) {
        self.gate = RestartGate::Open;
        self.departed = false;
    }

    fn begin_round(&mut self, at_ms: u64) {
        let serial = self.next_round_serial;
        self.next_round_serial += 1;
        self.state = TimerState::Running;
        self.round_id = Some(format!("round-{serial}"));
        self.focus_elapsed_ms = 0;
        self.pause_reason = None;
        self.next_reminder_at_focus_ms = Some(self.config.focus_ms());
        self.reminders_emitted = 0;
        self.reminders_dismissed = false;
        self.break_elapsed_ms = 0;
        self.break_started_at_ms = None;
        self.break_last_at_ms = None;
        self.pending_reminder = None;
        // Not seeded with `at_ms`: the sample that opens a round is the first
        // sample allowed to credit, and seeding it would make the duplicate
        // check reject exactly that one.
        self.last_credit_at_ms = None;
        // The previous round's *display* summary survives the start of this one
        // and is cleared by the first credited sample instead (see `observe`).
        //
        // `pending_rounds` is not touched here, deliberately. Starting a round is
        // the one event most likely to happen while an older round is still
        // unwritten, so this is exactly the place where clearing it would lose a
        // session.
        let _ = at_ms;
        self.departed = false;
    }

    fn finish_round(&mut self, ended_by: RoundEnd) {
        if let Some(round_id) = self.round_id.clone() {
            let event_seq = self.next_event_seq;
            self.next_event_seq += 1;
            let finished = FinishedRound {
                round_id,
                focus_elapsed_ms: self.focus_elapsed_ms,
                ended_by,
                event_seq,
            };
            // Two channels, one source. The display copy is dropped by the next
            // credited sample; the queued copy waits for an acknowledgement.
            self.last_round = Some(finished.clone());
            self.pending_rounds.push(finished);
            // Counted by kind, and only when a round actually existed. A second
            // `FinishRound` with nothing open is a no-op, not a second session.
            //
            // Every end of a round is a completed study session, because a round
            // that reached its break target (or was ended early) is exactly what
            // the product counts as "one study session". The break counter is a
            // separate question: only a break that ran its full length counts,
            // so a skipped one increments the session but not the break.
            self.completed_sessions += 1;
            if ended_by == RoundEnd::BreakCompleted {
                self.completed_breaks += 1;
            }
        }
        // Only a round the user ended by hand leaves the gate shut. A break that
        // ran out, or was skipped, is a natural end and arms the next round.
        if ended_by == RoundEnd::Finished {
            self.gate = RestartGate::AwaitingDeparture;
            self.departed = false;
        }
        self.state = TimerState::Stopped;
        self.round_id = None;
        self.focus_elapsed_ms = 0;
        self.pause_reason = None;
        self.next_reminder_at_focus_ms = None;
        self.reminders_emitted = 0;
        self.reminders_dismissed = false;
        self.break_elapsed_ms = 0;
        self.break_started_at_ms = None;
        self.break_last_at_ms = None;
        self.pending_reminder = None;
        self.last_credit_at_ms = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{
        ContextSample, Foreground, MockClock, SceneClassifier, SceneConfig, SessionEvent, StudyApp,
    };

    /// Drives a classifier and a tracker together over a script.
    ///
    /// The scenes fed to the tracker come from the real classifier, so these
    /// tests also pin the boundary between the two layers: if the classifier
    /// ever starts crediting a debounce period, the totals here move.
    /// Arbitrary non-zero origin, so a "time went backwards" test has room to
    /// move without hitting zero.
    const BASE_MS: u64 = 1_000_000;

    struct Harness {
        at_ms: u64,
        /// Only used to construct samples; the harness sets every `at_ms`
        /// itself, so the clock's own position is cosmetic. It cannot be a
        /// `static` because `MockClock` keeps its state in a `RefCell`.
        clock: MockClock,
        classifier: SceneClassifier,
        tracker: StudyTracker,
        cues: Vec<TimerCue>,
    }

    impl Harness {
        fn new() -> Self {
            Self::with_config(TrackerConfig::default())
        }

        fn with_config(config: TrackerConfig) -> Self {
            Self {
                // Origin sits one second before the first sample. The first
                // sample has no predecessor, so it reports no gap and credits
                // nothing; starting at 0 would make every script one second short
                // and put every boundary test one step off.
                at_ms: BASE_MS.saturating_sub(1_000),
                clock: MockClock::at_midnight("2026-12-03"),
                classifier: SceneClassifier::new(SceneConfig::default()),
                tracker: StudyTracker::new(config),
                cues: Vec::new(),
            }
        }

        /// Advance by one second and feed the classifier one sample.
        fn second(&mut self, sample: ContextSample) -> SceneVerdict {
            self.at_ms += 1_000;
            let sample = ContextSample {
                at_ms: self.at_ms,
                ..sample
            };
            self.tick(sample)
        }

        fn tick(&mut self, sample: ContextSample) -> SceneVerdict {
            let verdict = self.classifier.observe(&sample);
            self.apply(&verdict);
            verdict
        }

        fn apply(&mut self, verdict: &SceneVerdict) {
            let input = TrackerInput::from_verdict(verdict);
            if let Some(cue) = self.tracker.observe(input) {
                self.cues.push(cue);
            }
        }

        fn command(&mut self, command: TrackerCommand) {
            if let Some(cue) = self.tracker.command(command, self.at_ms) {
                self.cues.push(cue);
            }
        }

        /// One sample per second in a study application.
        ///
        /// Note that `seconds(n)` from a fresh harness leaves the round with
        /// `n - 10` seconds of credit, not `n`: the ten debounce samples carry
        /// `study_allowed = false`. Tests that care about the total therefore
        /// either add the debounce explicitly or use [`Harness::study_exactly`].
        fn study_seconds(&mut self, app: StudyApp, seconds: u64) {
            for _ in 0..seconds {
                self.second(ContextSample::studying(&self.clock, app));
            }
        }

        /// Study for `minutes` more minutes of credit, on top of whatever has
        /// already accrued.
        ///
        /// This is the "and then two more minutes" helper: it reads the current
        /// total first, so a test may chain it after a debounce, a pause or a
        /// gap without recomputing an absolute target by hand.
        fn study_for(&mut self, app: StudyApp, minutes: u64) {
            let target = self.tracker.focus_elapsed_ms() + minutes * 60 * 1_000;
            self.study_until(app, target, minutes);
        }

        /// Study until exactly `minutes` of credit has accrued, measured from
        /// the start of the round.
        ///
        /// Fails loudly rather than overshooting, so a test that says "45
        /// minutes" gets 45 minutes and one extra sample to prove the reminder
        /// does not need more than that.
        fn study_exactly(&mut self, app: StudyApp, minutes: u64) -> SceneVerdict {
            let target = minutes * 60 * 1_000;
            self.study_until(app, target, minutes)
        }

        fn study_until(
            &mut self,
            app: StudyApp,
            target: u64,
            minutes: u64,
        ) -> SceneVerdict {
            assert!(
                self.tracker.focus_elapsed_ms() <= target,
                "asked for {minutes} minutes but already at {} ms",
                self.tracker.focus_elapsed_ms()
            );
            let mut last = None;
            let mut stalled = 0_u32;
            while self.tracker.focus_elapsed_ms() < target {
                let before = self.tracker.focus_elapsed_ms();
                last = Some(self.second(ContextSample::studying(&self.clock, app)));
                if self.tracker.focus_elapsed_ms() > before {
                    stalled = 0;
                } else {
                    // The debounce legitimately credits nothing for its ten
                    // samples; anything longer means the round never opens and
                    // the loop would run forever.
                    stalled += 1;
                    assert!(
                        stalled <= 15,
                        "credit stalled at {before} ms for {stalled} samples \
                         while reaching {target} ms (state {:?}, reason {:?})",
                        self.tracker.state(),
                        self.tracker.pause_reason()
                    );
                }
            }
            assert_eq!(
                self.tracker.focus_elapsed_ms(),
                target,
                "asked for exactly {minutes} minutes"
            );
            last.expect("at least one sample")
        }

        /// Sit in a non-study application for `seconds`, one sample per second.
        fn other_for(&mut self, seconds: u64) {
            for _ in 0..seconds {
                self.second(ContextSample::on(&self.clock, Foreground::Other));
            }
        }

        /// Sit in our own window for `seconds`, one sample per second.
        fn self_window_for(&mut self, seconds: u64) {
            for _ in 0..seconds {
                self.second(ContextSample::on(&self.clock, Foreground::SelfWindow));
            }
        }

        /// An unreadable foreground for `seconds`.
        fn unknown_for(&mut self, seconds: u64) {
            for _ in 0..seconds {
                self.second(ContextSample::on(&self.clock, Foreground::Unknown));
            }
        }

        /// A study sample flagged fullscreen for `seconds`: the DND case.
        fn fullscreen_for(&mut self, app: StudyApp, seconds: u64) {
            for _ in 0..seconds {
                self.second(ContextSample::studying(&self.clock, app).with_fullscreen(true));
            }
        }

        /// Apply a session event and then `seconds` of study samples, which is
        /// what a locked or suspended machine looks like to the classifier.
        fn session_for(&mut self, event: SessionEvent, app: StudyApp, seconds: u64) {
            self.classifier.on_session_event(event, self.at_ms);
            for _ in 0..seconds {
                self.second(ContextSample::studying(&self.clock, app));
            }
        }

        /// Samples whose timestamps the harness sets itself. Used where the
        /// clock must stall or jump rather than tick.
        fn sample_at(&mut self, at_ms: u64, foreground: Foreground) -> SceneVerdict {
            self.at_ms = at_ms;
            let sample = ContextSample {
                at_ms,
                ..ContextSample::on(&self.clock, foreground)
            };
            self.tick(sample)
        }

        fn reminder_count(&self) -> usize {
            self.cues
                .iter()
                .filter(|cue| matches!(cue, TimerCue::BreakDue { .. }))
                .count()
        }

        fn finished_count(&self) -> usize {
            self.cues
                .iter()
                .filter(|cue| matches!(cue, TimerCue::BreakFinished { .. }))
                .count()
        }
    }

    #[test]
    fn the_44_58_to_45_00_boundary_raises_exactly_one_reminder() {
        let mut h = Harness::new();
        // The first ten seconds are the debounce, so the round opens at 10 s and
        // the 45-minute mark is reached 2 700 s after that.
        h.study_exactly(StudyApp::VsCode, 45);

        assert_eq!(
            h.reminder_count(),
            1,
            "one reminder at the boundary, got {:?}",
            h.cues
        );
        assert_eq!(h.tracker.state(), TimerState::BreakDue);
    }

    #[test]
    fn the_reminder_fires_on_the_sample_that_crosses_45_minutes() {
        // 44:58 of credit is not enough; the next second is.
        let config = TrackerConfig {
            focus_seconds: 45 * 60,
            ..TrackerConfig::default()
        };
        let mut h = Harness::with_config(config);
        h.study_seconds(StudyApp::VsCode, 10); // debounce
        assert_eq!(h.tracker.focus_elapsed_ms(), 0, "debounce credits nothing");

        h.study_seconds(StudyApp::VsCode, 44 * 60 + 58);
        assert_eq!(h.tracker.focus_elapsed_ms(), 2_698_000);
        assert_eq!(h.reminder_count(), 0, "44:58 is not 45:00");

        h.study_seconds(StudyApp::VsCode, 1);
        assert_eq!(h.tracker.focus_elapsed_ms(), 2_699_000);
        assert_eq!(h.reminder_count(), 0, "44:59 is not 45:00");

        h.study_seconds(StudyApp::VsCode, 1);
        assert_eq!(h.tracker.focus_elapsed_ms(), 2_700_000);
        assert_eq!(h.reminder_count(), 1, "45:00 must remind exactly once");
    }

    #[test]
    fn study_keeps_accruing_after_the_reminder_and_does_not_re_remind() {
        let mut h = Harness::new();
        h.study_exactly(StudyApp::VsCode, 45);
        assert_eq!(h.reminder_count(), 1);

        // Rule: break_due still allows study. Two more minutes must count.
        h.study_for(StudyApp::VsCode, 2);

        assert_eq!(h.tracker.state(), TimerState::BreakDue);
        let expected = (45 * 60 + 2 * 60) * 1_000;
        assert_eq!(h.tracker.focus_elapsed_ms(), expected);
        assert_eq!(
            h.reminder_count(),
            1,
            "the same reminder must not repeat while unanswered"
        );
    }

    #[test]
    fn snoozing_waits_for_five_minutes_of_study_not_five_minutes_of_clock() {
        let mut h = Harness::new();
        h.study_exactly(StudyApp::VsCode, 45);
        let at_reminder = h.tracker.focus_elapsed_ms();
        h.command(TrackerCommand::SnoozeBreak);

        assert_eq!(
            h.tracker.snapshot().next_reminder_at_focus_ms,
            Some(at_reminder + 5 * 60 * 1_000)
        );

        // Two minutes of study, then ten minutes away, then the rest.
        h.study_for(StudyApp::VsCode, 2);
        let wall_before_away = h.at_ms;
        h.other_for(10 * 60);
        assert_eq!(h.reminder_count(), 1, "time away is not study time");
        assert_eq!(
            h.at_ms - wall_before_away,
            10 * 60 * 1_000,
            "the ten minutes away did elapse on the wall clock"
        );

        h.study_for(StudyApp::VsCode, 3);
        assert_eq!(
            h.reminder_count(),
            2,
            "five minutes of study after snoozing must remind again"
        );
        // Both clocks agree on how much study happened, and the ten minutes
        // away show up only in the wall clock: that is the whole point of
        // measuring the snooze in study time.
        assert_eq!(h.tracker.focus_elapsed_ms(), (45 * 60 + 5 * 60) * 1_000);
    }

    #[test]
    fn switching_applications_does_not_credit_the_switch_second() {
        let mut h = Harness::new();
        h.study_for(StudyApp::VsCode, 11);
        let before = h.tracker.focus_elapsed_ms();

        // One sample in a different whitelisted app: the classifier discounts
        // that interval, so the total must not move.
        h.second(ContextSample::studying(&h.clock, StudyApp::Clion));
        assert_eq!(
            h.tracker.focus_elapsed_ms(),
            before,
            "the switching interval straddles two applications"
        );

        h.study_for(StudyApp::Clion, 1);
        assert_eq!(h.tracker.focus_elapsed_ms(), before + 60_000);
        assert_eq!(h.tracker.round_id(), Some("round-1"), "one round, not two");
    }

    #[test]
    fn a_non_study_application_pauses_without_ending_the_round() {
        let mut h = Harness::new();
        h.study_for(StudyApp::VsCode, 2);
        let before = h.tracker.focus_elapsed_ms();
        assert!(before > 0);

        h.other_for(30);
        assert_eq!(h.tracker.state(), TimerState::Paused);
        assert_eq!(h.tracker.pause_reason(), Some(PauseReason::ContextIneligible));
        assert_eq!(h.tracker.focus_elapsed_ms(), before, "away time is not study");
        assert_eq!(h.tracker.round_id(), Some("round-1"));

        // Coming back resumes the same round: the study context survived the
        // visit to the other application, so no new round is created. The
        // debounce is owed again, though, so the first ten seconds credit
        // nothing even though the state is `running` throughout.
        h.study_seconds(StudyApp::VsCode, 10);
        assert_eq!(
            h.tracker.focus_elapsed_ms(),
            before,
            "the second debounce credits nothing"
        );
        assert_eq!(
            h.tracker.state(),
            TimerState::Paused,
            "the debounce is not study, so the pause holds"
        );
        assert_eq!(h.tracker.round_id(), Some("round-1"), "one round, not two");

        h.study_seconds(StudyApp::VsCode, 1);
        assert_eq!(h.tracker.focus_elapsed_ms(), before + 1_000);
        assert_eq!(h.tracker.state(), TimerState::Running, "same round resumes");
    }

    #[test]
    fn our_own_window_credits_nothing_but_keeps_the_round() {
        let mut h = Harness::new();
        h.study_for(StudyApp::VsCode, 2);
        let before = h.tracker.focus_elapsed_ms();

        // Twenty seconds in the companion window: inside the thirty-second
        // grace, so the classifier keeps the context (`SelfWindowRetained`)
        // while refusing to credit anything.
        for _ in 0..20 {
            h.second(ContextSample::on(&h.clock, Foreground::SelfWindow));
        }

        assert_eq!(h.tracker.focus_elapsed_ms(), before, "our window never counts");
        assert_eq!(
            h.tracker.state(),
            TimerState::Running,
            "inside the grace the round is held, not paused"
        );
        assert_eq!(h.tracker.round_id(), Some("round-1"));

        // Returning within the tolerance resumes without a new debounce.
        h.study_seconds(StudyApp::VsCode, 1);
        assert_eq!(h.tracker.focus_elapsed_ms(), before + 1_000);
    }

    #[test]
    fn staying_in_our_own_window_past_the_grace_pauses_the_round() {
        let mut h = Harness::new();
        h.study_for(StudyApp::VsCode, 2);
        let before = h.tracker.focus_elapsed_ms();

        // Past thirty seconds the context is dropped: the round survives but
        // goes to `paused`, and coming back costs a fresh debounce.
        for _ in 0..40 {
            h.second(ContextSample::on(&h.clock, Foreground::SelfWindow));
        }
        assert_eq!(h.tracker.focus_elapsed_ms(), before);
        assert_eq!(h.tracker.state(), TimerState::Paused);
        assert_eq!(
            h.tracker.pause_reason(),
            Some(PauseReason::ContextIneligible)
        );
        assert_eq!(h.tracker.round_id(), Some("round-1"), "still the same round");
    }

    #[test]
    fn an_unknown_foreground_credits_nothing() {
        let mut h = Harness::new();
        h.study_for(StudyApp::VsCode, 2);
        let before = h.tracker.focus_elapsed_ms();

        for _ in 0..10 {
            h.second(ContextSample::on(&h.clock, Foreground::Unknown));
        }

        assert_eq!(h.tracker.focus_elapsed_ms(), before);
        assert_eq!(h.tracker.state(), TimerState::Paused);
        assert_eq!(h.tracker.pause_reason(), Some(PauseReason::Unavailable));
    }

    #[test]
    fn idle_at_the_rest_threshold_pauses_the_round() {
        let mut h = Harness::new();
        h.study_for(StudyApp::VsCode, 2);
        let before = h.tracker.focus_elapsed_ms();

        // 299 s of idle is still study; 300 s is rest.
        h.second(ContextSample::studying(&h.clock, StudyApp::VsCode).with_idle_ms(299_000));
        assert_eq!(h.tracker.state(), TimerState::Running);
        assert!(h.tracker.focus_elapsed_ms() > before);

        let before_rest = h.tracker.focus_elapsed_ms();
        h.second(ContextSample::studying(&h.clock, StudyApp::VsCode).with_idle_ms(300_000));
        assert_eq!(h.tracker.state(), TimerState::Paused);
        assert_eq!(h.tracker.pause_reason(), Some(PauseReason::ContextIneligible));
        assert_eq!(
            h.tracker.focus_elapsed_ms(),
            before_rest,
            "the sample that enters rest credits nothing"
        );
    }

    #[test]
    fn a_gap_longer_than_six_seconds_is_not_credited() {
        let mut h = Harness::new();
        h.study_for(StudyApp::VsCode, 2);
        let before = h.tracker.focus_elapsed_ms();

        // Ten minutes pass with no samples: the classifier calls the next one
        // untrusted, so nothing back-fills.
        let next = h.at_ms + 600_000;
        h.sample_at(next, Foreground::Study(StudyApp::VsCode));
        assert_eq!(
            h.tracker.focus_elapsed_ms(),
            before,
            "an unobserved ten minutes must not be credited"
        );

        // The debounce then runs again from scratch.
        h.study_seconds(StudyApp::VsCode, 10);
        assert_eq!(h.tracker.focus_elapsed_ms(), before);
        h.study_seconds(StudyApp::VsCode, 1);
        assert_eq!(h.tracker.focus_elapsed_ms(), before + 1_000);
    }

    #[test]
    fn accepting_a_break_freezes_study_and_counts_wall_time() {
        let mut h = Harness::new();
        h.study_exactly(StudyApp::VsCode, 45);
        let at_reminder = h.tracker.focus_elapsed_ms();

        h.command(TrackerCommand::AcceptBreak);
        assert_eq!(h.tracker.state(), TimerState::OnBreak);
        assert_eq!(h.tracker.snapshot().break_remaining_ms, Some(5 * 60 * 1_000));

        // No input needed: idle is fine, the user is resting.
        h.other_for(2 * 60);
        assert_eq!(h.tracker.state(), TimerState::OnBreak);
        assert_eq!(h.tracker.focus_elapsed_ms(), at_reminder);
        assert_eq!(h.tracker.snapshot().break_remaining_ms, Some(3 * 60 * 1_000));

        h.other_for(3 * 60);
        assert_eq!(h.finished_count(), 1, "the break finishes exactly once");
        assert_eq!(h.tracker.state(), TimerState::Stopped);
        assert_eq!(h.tracker.round_id(), None);
        let finished = h.tracker.snapshot().last_round.expect("a round summary");
        assert_eq!(finished.ended_by, RoundEnd::BreakCompleted);
    }

    #[test]
    fn a_locked_session_freezes_the_break_rather_than_spending_it() {
        let mut h = Harness::new();
        h.study_exactly(StudyApp::VsCode, 45);
        h.command(TrackerCommand::AcceptBreak);

        // One minute of break, then the screen locks for an hour.
        h.other_for(60);
        let elapsed_before_lock = 60;

        for _ in 0..10 {
            // Locked samples arrive with a gap the classifier treats as
            // trusted (one second), so only the pause reason matters here.
            h.second(ContextSample::studying(&h.clock, StudyApp::VsCode));
        }
        let _ = elapsed_before_lock;

        // Feed a locked session: the scene is paused/session_inactive.
        h.classifier.on_session_event(SessionEvent::Lock, h.at_ms);
        for _ in 0..120 {
            h.second(ContextSample::studying(&h.clock, StudyApp::VsCode));
        }
        let held = h.tracker.snapshot().break_remaining_ms.expect("still on break");
        assert!(
            held > 3 * 60 * 1_000,
            "the locked time must not have been spent, remaining {held}"
        );
        assert_eq!(h.tracker.state(), TimerState::OnBreak);
    }

    #[test]
    fn dismissing_keeps_the_round_quiet() {
        let mut h = Harness::new();
        h.study_exactly(StudyApp::VsCode, 45);
        assert_eq!(h.reminder_count(), 1);

        h.command(TrackerCommand::DismissBreak);
        assert_eq!(h.tracker.state(), TimerState::Running);
        assert_eq!(h.tracker.snapshot().pending_reminder, None);

        // Another hour of study: nothing more is said in this round.
        h.study_for(StudyApp::VsCode, 60);
        assert_eq!(h.reminder_count(), 1, "a dismissed round stays quiet");
        assert_eq!(h.tracker.round_id(), Some("round-1"));
    }

    #[test]
    fn finishing_a_round_does_not_restart_it_while_the_ide_stays_in_front() {
        let mut h = Harness::new();
        h.study_for(StudyApp::VsCode, 3);
        h.command(TrackerCommand::FinishRound);

        assert_eq!(h.tracker.state(), TimerState::Stopped);
        assert_eq!(h.tracker.round_id(), None);
        assert_eq!(
            h.tracker.snapshot().restart_gate,
            RestartGate::AwaitingDeparture,
            "a manual finish closes the gate"
        );

        // The IDE is still the foreground window for the next thirty minutes,
        // one sample per second. Plan §5.4: that alone must not open a round.
        h.study_seconds(StudyApp::VsCode, 30 * 60);
        assert_eq!(
            h.tracker.state(),
            TimerState::Stopped,
            "the same app staying in front does not restart the round"
        );
        assert_eq!(h.tracker.round_id(), None);
        assert_eq!(h.tracker.focus_elapsed_ms(), 0);
        assert_eq!(
            h.tracker.snapshot().restart_gate,
            RestartGate::AwaitingDeparture,
            "an hour of uninterrupted IDE does not open the gate"
        );
    }

    #[test]
    fn a_manual_pause_is_not_lifted_by_recovering_context() {
        let mut h = Harness::new();
        h.study_for(StudyApp::VsCode, 2);
        h.command(TrackerCommand::Pause);
        assert_eq!(h.tracker.pause_reason(), Some(PauseReason::ManualPause));
        let frozen = h.tracker.focus_elapsed_ms();

        // Context stays perfect for two minutes: the round must not resume.
        // A manual pause credits nothing, so the samples go through by hand
        // rather than through `study_for`, which waits for the total to move.
        h.study_seconds(StudyApp::VsCode, 2 * 60);
        assert_eq!(h.tracker.state(), TimerState::Paused);
        assert_eq!(h.tracker.focus_elapsed_ms(), frozen);

        h.command(TrackerCommand::Resume);
        assert_eq!(h.tracker.state(), TimerState::Running);
        h.study_seconds(StudyApp::VsCode, 1);
        assert_eq!(h.tracker.focus_elapsed_ms(), frozen + 1_000);
    }

    #[test]
    fn a_manual_pause_outranks_an_environmental_one() {
        let mut h = Harness::new();
        h.study_for(StudyApp::VsCode, 2);
        h.command(TrackerCommand::Pause);

        // The environment goes bad, then good again.
        h.other_for(5);
        assert_eq!(
            h.tracker.pause_reason(),
            Some(PauseReason::ManualPause),
            "the manual pause survives the environment changing"
        );
        h.study_seconds(StudyApp::VsCode, 2);
        assert_eq!(h.tracker.state(), TimerState::Paused, "still the user's pause");
    }

    #[test]
    fn an_environmental_pause_lifts_on_its_own() {
        let mut h = Harness::new();
        h.study_for(StudyApp::VsCode, 2);
        h.other_for(10);
        assert_eq!(h.tracker.pause_reason(), Some(PauseReason::ContextIneligible));

        // Back in the study app. The debounce is owed again, and the pause only
        // lifts once the scene is `study`: the tenth sample is the turning
        // point, and no command is needed.
        h.study_seconds(StudyApp::VsCode, 10);
        assert_eq!(
            h.tracker.state(),
            TimerState::Paused,
            "the debounce is not study, so the pause holds"
        );
        h.study_seconds(StudyApp::VsCode, 1);
        assert_eq!(h.tracker.state(), TimerState::Running, "no command needed");
    }

    #[test]
    fn a_backwards_clock_credits_nothing_and_never_goes_negative() {
        let mut h = Harness::new();
        h.study_seconds(StudyApp::VsCode, 10);
        h.study_seconds(StudyApp::VsCode, 10);
        let before = h.tracker.focus_elapsed_ms();
        assert!(before > 0);

        // A sample with an earlier timestamp than the last one.
        h.sample_at(5_000, Foreground::Study(StudyApp::VsCode));
        assert_eq!(h.tracker.focus_elapsed_ms(), before, "no credit, no debt");
    }

    #[test]
    fn a_repeated_timestamp_is_not_credited_twice() {
        let mut h = Harness::new();
        h.study_seconds(StudyApp::VsCode, 10);
        h.study_seconds(StudyApp::VsCode, 5);
        let before = h.tracker.focus_elapsed_ms();

        // The same instant delivered twice, both claiming one second of credit.
        let at = h.at_ms;
        h.sample_at(at, Foreground::Study(StudyApp::VsCode));
        h.sample_at(at, Foreground::Study(StudyApp::VsCode));

        assert_eq!(
            h.tracker.focus_elapsed_ms(),
            before,
            "the interval was already counted"
        );
    }

    #[test]
    fn a_break_can_be_skipped_early() {
        let mut h = Harness::new();
        h.study_exactly(StudyApp::VsCode, 45);
        h.command(TrackerCommand::AcceptBreak);
        h.other_for(60);
        h.command(TrackerCommand::SkipBreak);

        assert_eq!(h.tracker.state(), TimerState::Stopped);
        assert_eq!(h.finished_count(), 0, "skipping is not completing");
        let last = h.tracker.snapshot().last_round.expect("summary");
        assert_eq!(last.ended_by, RoundEnd::BreakSkipped);
    }

    #[test]
    fn starting_a_new_round_resets_the_round_id() {
        let mut h = Harness::new();
        h.study_for(StudyApp::VsCode, 1);
        assert_eq!(h.tracker.round_id(), Some("round-1"));
        h.command(TrackerCommand::FinishRound);
        h.command(TrackerCommand::StartRound);
        assert_eq!(h.tracker.round_id(), Some("round-2"));
        assert_eq!(h.tracker.focus_elapsed_ms(), 0);
    }

    #[test]
    fn reminders_are_identified_by_round_and_index() {
        let mut h = Harness::new();
        h.study_exactly(StudyApp::VsCode, 45);
        let first = h.cues[0].clone();
        assert_eq!(first.round_id(), "round-1");
        assert!(first.reminder_id().starts_with("round-1#reminder-"));

        h.command(TrackerCommand::SnoozeBreak);
        h.study_for(StudyApp::VsCode, 5);
        let second = h.cues[1].clone();
        assert_ne!(
            first.reminder_id(),
            second.reminder_id(),
            "a snoozed reminder is a different reminder"
        );
        assert!(second.reminder_id().ends_with("#reminder-2"));
        assert_eq!(
            h.cues[0].round_id(),
            h.cues[1].round_id(),
            "both belong to the same round"
        );
    }

    #[test]
    fn the_default_config_matches_the_product_defaults() {
        let config = TrackerConfig::default();
        assert_eq!(config.focus_seconds, 45 * 60);
        assert_eq!(config.break_seconds, 5 * 60);
        assert_eq!(config.snooze_seconds, 5 * 60);
    }

    #[test]
    fn every_pause_reason_but_the_manual_one_clears_itself() {
        assert!(!PauseReason::ManualPause.clears_automatically());
        for reason in [
            PauseReason::ContextIneligible,
            PauseReason::SessionLocked,
            PauseReason::SystemSuspended,
            PauseReason::FullscreenDnd,
            PauseReason::Unavailable,
        ] {
            assert!(reason.clears_automatically(), "{reason:?}");
        }
    }

    #[test]
    fn break_due_still_accepts_study_credit() {
        assert!(TimerState::Running.accepts_study_credit());
        assert!(TimerState::BreakDue.accepts_study_credit());
        assert!(!TimerState::Paused.accepts_study_credit());
        assert!(!TimerState::OnBreak.accepts_study_credit());
        assert!(!TimerState::Stopped.accepts_study_credit());
    }

    // ======================================================================
    // The restart gate (plan §5.4).
    //
    // After a manual finish the round must not come back on its own while the
    // same application keeps the foreground. Two things open it again: an
    // explicit start, or a departure the classifier is sure about followed by a
    // stable return.
    // ======================================================================

    /// Study for a couple of minutes and then press finish, leaving the harness
    /// ready to drive the gate.
    fn finish_a_round_by_hand(h: &mut Harness) {
        h.study_for(StudyApp::VsCode, 2);
        assert_eq!(h.tracker.state(), TimerState::Running);
        h.command(TrackerCommand::FinishRound);
        assert_eq!(h.tracker.state(), TimerState::Stopped);
        assert_eq!(h.tracker.snapshot().restart_gate, RestartGate::AwaitingDeparture);
    }

    #[test]
    fn gate_1_the_ide_staying_in_front_for_thirty_minutes_keeps_the_round_stopped() {
        let mut h = Harness::new();
        finish_a_round_by_hand(&mut h);
        let completed = h.tracker.snapshot().completed_sessions;

        h.study_seconds(StudyApp::VsCode, 30 * 60);

        assert_eq!(h.tracker.state(), TimerState::Stopped, "still stopped");
        assert_eq!(h.tracker.round_id(), None, "no round was created");
        assert_eq!(h.tracker.focus_elapsed_ms(), 0, "and nothing was credited");
        assert_eq!(
            h.tracker.snapshot().completed_sessions,
            completed,
            "no new session was opened, so none was completed either"
        );
        assert_eq!(
            h.tracker.snapshot().restart_gate,
            RestartGate::AwaitingDeparture
        );
    }

    #[test]
    fn gate_2_an_explicit_start_opens_a_new_round_while_the_ide_stays_in_front() {
        let mut h = Harness::new();
        finish_a_round_by_hand(&mut h);

        h.command(TrackerCommand::StartRound);
        assert_eq!(h.tracker.state(), TimerState::Running);
        assert_eq!(h.tracker.round_id(), Some("round-2"));
        assert_eq!(
            h.tracker.snapshot().restart_gate,
            RestartGate::Open,
            "an explicit start leaves the gate open"
        );

        h.study_seconds(StudyApp::VsCode, 1);
        assert_eq!(h.tracker.focus_elapsed_ms(), 1_000);
    }

    #[test]
    fn gate_3_leaving_for_another_application_and_returning_opens_a_new_round() {
        let mut h = Harness::new();
        finish_a_round_by_hand(&mut h);

        // A stable departure: ten seconds in another application.
        h.other_for(11);
        assert_eq!(
            h.tracker.snapshot().restart_gate,
            RestartGate::AwaitingDeparture,
            "leaving while stopped does not open a round by itself"
        );
        assert_eq!(h.tracker.state(), TimerState::Stopped);

        // Coming back: the debounce is owed again, and the tenth second is the
        // first stable one. That sample both opens the gate and opens the round.
        h.study_seconds(StudyApp::VsCode, 10);
        assert_eq!(
            h.tracker.state(),
            TimerState::Stopped,
            "a candidate return opens nothing"
        );
        h.study_seconds(StudyApp::VsCode, 1);
        assert_eq!(h.tracker.state(), TimerState::Running);
        assert_eq!(
            h.tracker.round_id(),
            Some("round-2"),
            "the return opens a new round"
        );
        // Counting starts at zero and one second lands: the eleven samples span
        // ten seconds, nine of which were the debounce, and only the interval
        // after the tenth sample is credited.
        assert_eq!(h.tracker.focus_elapsed_ms(), 1_000);
    }

    #[test]
    fn gate_4_our_own_window_does_not_lift_the_gate_however_long_it_stays() {
        let mut h = Harness::new();
        finish_a_round_by_hand(&mut h);

        // Two minutes in our own window: well past the thirty-second tolerance,
        // so the context is dropped, but the user never went anywhere.
        h.self_window_for(120);
        assert_eq!(
            h.tracker.snapshot().restart_gate,
            RestartGate::AwaitingDeparture,
            "our own window is not a departure"
        );

        h.study_seconds(StudyApp::VsCode, 11);
        assert_eq!(
            h.tracker.state(),
            TimerState::Stopped,
            "a return from our own window does not open a round"
        );
        assert_eq!(h.tracker.round_id(), None);
    }

    #[test]
    fn gate_5_an_unknown_foreground_does_not_lift_the_gate() {
        let mut h = Harness::new();
        finish_a_round_by_hand(&mut h);

        h.unknown_for(120);
        assert_eq!(
            h.tracker.snapshot().restart_gate,
            RestartGate::AwaitingDeparture,
            "'could not tell' is not 'they left'"
        );

        h.study_seconds(StudyApp::VsCode, 11);
        assert_eq!(h.tracker.state(), TimerState::Stopped);
        assert_eq!(h.tracker.round_id(), None);
    }

    #[test]
    fn gate_6_a_locked_or_suspended_session_does_not_lift_the_gate() {
        for event in [SessionEvent::Lock, SessionEvent::Suspend] {
            let mut h = Harness::new();
            finish_a_round_by_hand(&mut h);

            h.session_for(event, StudyApp::VsCode, 120);
            assert_eq!(
                h.tracker.snapshot().restart_gate,
                RestartGate::AwaitingDeparture,
                "{event:?} is the machine leaving, not the user"
            );

            // Unlock and keep studying: still no round.
            h.classifier
                .on_session_event(SessionEvent::Unlock, h.at_ms);
            h.study_seconds(StudyApp::VsCode, 11);
            assert_eq!(h.tracker.state(), TimerState::Stopped, "after {event:?}");
            assert_eq!(h.tracker.round_id(), None);
        }
    }

    #[test]
    fn gate_7_fullscreen_dnd_does_not_lift_the_gate() {
        let mut h = Harness::new();
        finish_a_round_by_hand(&mut h);

        h.fullscreen_for(StudyApp::VsCode, 120);
        assert_eq!(
            h.tracker.snapshot().restart_gate,
            RestartGate::AwaitingDeparture,
            "a fullscreen IDE is still the same session"
        );

        h.study_seconds(StudyApp::VsCode, 11);
        assert_eq!(h.tracker.state(), TimerState::Stopped);
        assert_eq!(h.tracker.round_id(), None);
    }

    #[test]
    fn gate_8_a_stale_sample_does_not_lift_the_gate() {
        let mut h = Harness::new();
        finish_a_round_by_hand(&mut h);

        // Ten minutes with no samples: the next one closes an untrusted gap. It
        // arrives on another application, but a gap is not evidence — the user
        // may have been in the IDE the whole time.
        let next = h.at_ms + 600_000;
        let gap = h.sample_at(next, Foreground::Other);
        assert!(!gap.gap_trusted);
        assert_eq!(gap.foreground_stability, ForegroundStability::SessionInactive);
        assert_eq!(
            h.tracker.snapshot().restart_gate,
            RestartGate::AwaitingDeparture,
            "a gap says nothing about where the user went"
        );
        assert_eq!(h.tracker.state(), TimerState::Stopped);

        // One more sample only. If the gap had been believed, this single sample
        // of study would read as a return and open the round; it must not.
        h.study_seconds(StudyApp::VsCode, 1);
        assert_eq!(
            h.tracker.snapshot().restart_gate,
            RestartGate::AwaitingDeparture,
            "an untrusted sample must not count as a departure"
        );
        assert_eq!(
            h.tracker.state(),
            TimerState::Stopped,
            "no departure was ever confirmed, so there is nothing to return from"
        );

        // The gate still works normally afterwards: the real departure is still
        // needed, and still enough. The stale sample above dropped the study
        // context, so the return owes a full debounce again.
        h.other_for(11);
        assert_eq!(
            h.tracker.state(),
            TimerState::Stopped,
            "a departure on its own does not open a round"
        );
        h.study_seconds(StudyApp::VsCode, 11);
        assert_eq!(h.tracker.state(), TimerState::Running);
        assert_eq!(h.tracker.round_id(), Some("round-2"));
    }

    #[test]
    fn gate_9_nine_seconds_away_then_returning_does_not_open_a_new_round() {
        let mut h = Harness::new();
        finish_a_round_by_hand(&mut h);

        // Nine seconds in another application: ten samples, one second short of
        // the debounce, so the classifier is still reporting a candidate.
        h.other_for(10);
        assert_eq!(
            h.tracker.state(),
            TimerState::Stopped,
            "a candidate departure opens nothing"
        );

        h.study_seconds(StudyApp::VsCode, 3);
        assert_eq!(
            h.tracker.snapshot().restart_gate,
            RestartGate::AwaitingDeparture,
            "nine seconds away was never confirmed, so there is no return"
        );
        assert_eq!(
            h.tracker.state(),
            TimerState::Stopped,
            "the IDE staying in front still must not restart the round"
        );
        assert_eq!(h.tracker.round_id(), None);
    }

    #[test]
    fn gate_10_the_candidate_study_phase_of_a_return_is_not_read_as_a_departure() {
        // This is the defect the classifier fix exists for. Returning to a study
        // application passes through `idle / no_qualifying_window` while it
        // debounces, which is the very same verdict a browser produces. If the
        // gate read the scene alone it would call that stretch a departure and
        // open the round the instant the debounce completed — with no
        // `StableOther` ever seen. The context here was dropped, so the return
        // really does owe a full ten seconds.
        let mut h = Harness::new();
        finish_a_round_by_hand(&mut h);

        // Our own window past the tolerance: the context is dropped, but this is
        // not a departure.
        h.self_window_for(45);
        assert_eq!(
            h.tracker.snapshot().restart_gate,
            RestartGate::AwaitingDeparture,
            "our own window is never a departure"
        );

        // Back on the IDE: ten seconds of `CandidateStudy`, then `StableStudy`.
        // The candidate stretch must not be mistaken for leaving, and the stable
        // sample must not open the gate either — no departure was ever seen.
        h.study_seconds(StudyApp::VsCode, 11);
        assert_eq!(
            h.tracker.snapshot().restart_gate,
            RestartGate::AwaitingDeparture,
            "a return that never had a departure does not open the gate"
        );
        assert_eq!(h.tracker.state(), TimerState::Stopped);
        assert_eq!(h.tracker.round_id(), None);
    }

    #[test]
    fn gate_13_switching_between_two_study_applications_does_not_lift_the_gate() {
        let mut h = Harness::new();
        finish_a_round_by_hand(&mut h);

        // Move to a different whitelisted application: still studying, so the
        // round continues — but it was ended by hand, so no new one may open.
        h.study_seconds(StudyApp::Clion, 30);
        assert_eq!(
            h.tracker.snapshot().restart_gate,
            RestartGate::AwaitingDeparture,
            "another study app is not a departure"
        );
        assert_eq!(h.tracker.state(), TimerState::Stopped);
        assert_eq!(h.tracker.round_id(), None);
        assert_eq!(h.tracker.focus_elapsed_ms(), 0);

        // And back again, repeatedly. Six switches, a minute each.
        for _ in 0..3 {
            h.study_seconds(StudyApp::VsCode, 60);
            h.study_seconds(StudyApp::PyCharm, 60);
        }
        assert_eq!(
            h.tracker.state(),
            TimerState::Stopped,
            "switching between study apps never restarts the round"
        );
        assert_eq!(h.tracker.snapshot().completed_sessions, 1);
    }

    #[test]
    fn stats_9_finishing_twice_counts_one_session() {
        let mut h = Harness::new();
        finish_a_round_by_hand(&mut h);
        assert_eq!(h.tracker.snapshot().completed_sessions, 1);

        // Nothing is open, so these are no-ops.
        h.command(TrackerCommand::FinishRound);
        h.command(TrackerCommand::FinishRound);
        h.command(TrackerCommand::FinishRound);

        assert_eq!(
            h.tracker.snapshot().completed_sessions,
            1,
            "a finish with nothing open is not a second session"
        );
        assert_eq!(h.tracker.snapshot().completed_breaks, 0);
    }

    #[test]
    fn stats_10_a_completed_break_counts_once_and_a_skipped_one_does_not() {
        // A break that runs out: one completed break, one completed session.
        let mut h = Harness::new();
        h.study_exactly(StudyApp::VsCode, 45);
        h.command(TrackerCommand::AcceptBreak);
        h.other_for(5 * 60);
        assert_eq!(h.tracker.snapshot().completed_breaks, 1);
        assert_eq!(h.tracker.snapshot().completed_sessions, 1);

        // A break cut short: one completed session, no completed break.
        let mut h = Harness::new();
        h.study_exactly(StudyApp::VsCode, 45);
        h.command(TrackerCommand::AcceptBreak);
        h.other_for(60);
        h.command(TrackerCommand::SkipBreak);
        assert_eq!(h.tracker.snapshot().completed_breaks, 0, "skipped is not completed");
        assert_eq!(h.tracker.snapshot().completed_sessions, 1);
    }

    #[test]
    fn gate_11_a_new_round_gets_a_fresh_id() {
        let mut h = Harness::new();
        h.study_for(StudyApp::VsCode, 1);
        assert_eq!(h.tracker.round_id(), Some("round-1"));
        h.command(TrackerCommand::FinishRound);
        h.command(TrackerCommand::StartRound);
        assert_eq!(h.tracker.round_id(), Some("round-2"));

        h.study_for(StudyApp::VsCode, 1);
        h.command(TrackerCommand::FinishRound);
        // A gate-opened round gets an id from the same counter. Eleven timed
        // samples are the ten seconds a stable departure needs.
        h.other_for(11);
        h.study_seconds(StudyApp::VsCode, 11);
        assert_eq!(
            h.tracker.round_id(),
            Some("round-3"),
            "a gate-opened round has its own id too"
        );
    }

    #[test]
    fn gate_12_the_last_summary_survives_a_new_round_starting() {
        let mut h = Harness::new();
        h.study_for(StudyApp::VsCode, 3);
        let finished_ms = h.tracker.focus_elapsed_ms();
        h.command(TrackerCommand::FinishRound);
        assert_eq!(
            h.tracker.snapshot().last_round.as_ref().map(|r| r.focus_elapsed_ms),
            Some(finished_ms),
            "the summary keeps its own total"
        );

        // A new round starts: the summary must not be overwritten by the fresh,
        // still-empty round.
        h.command(TrackerCommand::StartRound);
        assert_eq!(h.tracker.focus_elapsed_ms(), 0);
        let summary = h.tracker.snapshot().last_round.expect("summary still there");
        assert_eq!(summary.round_id, "round-1");
        assert_eq!(summary.focus_elapsed_ms, finished_ms);
        assert_eq!(summary.ended_by, RoundEnd::Finished);

        // And once the new round starts crediting, the summary is cleared: it
        // describes what just ended, not what is running now.
        h.study_seconds(StudyApp::VsCode, 1);
        assert_eq!(h.tracker.focus_elapsed_ms(), 1_000);
    }
}
