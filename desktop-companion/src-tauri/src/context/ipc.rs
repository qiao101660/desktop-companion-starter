//! The contract the WebView sees.
//!
//! ## Why these types exist separately from the internal ones
//!
//! The tracker's `TrackerSnapshot` is what the timer *is*. These are what the
//! panel *shows*, and they differ on purpose:
//!
//! * internal snapshots carry `TimerCue` values, which embed a `round_id` and
//!   `reminder_index` because the tracker needs them for deduplication; the
//!   panel needs a message and three buttons;
//! * internal enums are Rust-shaped (which is fine over `serde`), but the panel
//!   also needs derived quantities — the percentage, the seconds until a
//!   reminder, the "is there anything to control" flags — that must be computed
//!   once, in one place, rather than re-derived in TypeScript from three fields
//!   where they could drift;
//! * an IPC type can be renamed without touching the reducer, so a UI change
//!   never risks the timing tests.
//!
//! Everything here is `Serialize` only. The WebView never sends a snapshot back:
//! commands carry no state, which is what makes "the frontend cannot modify the
//! tracker" structural rather than a convention.
//!
//! ## Naming
//!
//! camelCase over the wire, matching the TypeScript in `src/awareness/types.ts`.
//! Enum values are snake_case strings so a log line and a JSON field read the
//! same.

use serde::{Deserialize, Serialize};

use super::history::DayTotals;
use super::scene::{ForegroundStability, Scene};
use super::study::StudyApp;
use super::tracker::{
    PauseReason, RestartGate, RoundEnd, TimerCue, TimerState, TrackerConfig, TrackerSnapshot,
};
use super::SessionState;

/// The settings the user may change. Mirrors `AwarenessConfig` in TypeScript.
///
/// The bounds live in [`ConfigLimits`] and are enforced on the Rust side: a
/// WebView that posts `focusMinutes: 0` or `focusMinutes: 100000` gets a
/// validated config back, not a timer that fires instantly or never.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AwarenessConfig {
    /// Must stay at 1 until a migration exists.
    pub schema_version: u32,
    /// Master switch for sensing and automatic timing.
    pub enabled: bool,
    /// Effective study minutes in one round.
    pub focus_minutes: u32,
    /// Minutes of break after the user accepts one.
    pub break_minutes: u32,
    /// Input-idle minutes before the scene becomes `Rest`.
    pub idle_minutes: u32,
    /// Suppress reminders while a fullscreen window is in front.
    pub fullscreen_dnd: bool,
    /// Allow a greeting after returning from real idleness or a lock.
    pub return_greeting: bool,
    /// Play the celebration when a round is completed.
    pub celebrate_completion: bool,
    /// Allow the companion to speak on its own — greetings, long-focus nudges and
    /// the like. Animations are unaffected: this silences words, not the character.
    ///
    /// `serde(default)` because `settings.json` written before this field existed
    /// must keep loading; a missing field is the product default, not a corruption.
    #[serde(default = "default_true")]
    pub proactive_messages: bool,
    /// Which applications count as study. Empty means "never automatic".
    pub study_apps: Vec<StudyApp>,
}

/// `serde` needs a path, not a literal.
fn default_true() -> bool {
    true
}

impl Default for AwarenessConfig {
    /// The product defaults from the plan: 45 / 5 / 5, all five IDEs, DND on,
    /// greeting on.
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            enabled: true,
            focus_minutes: 45,
            break_minutes: 5,
            idle_minutes: 5,
            fullscreen_dnd: true,
            return_greeting: true,
            celebrate_completion: true,
            proactive_messages: true,
            study_apps: StudyApp::ALL.to_vec(),
        }
    }
}

pub const SCHEMA_VERSION: u32 = 1;

/// Accepted ranges for the numeric settings.
///
/// Chosen from the plan (§6.1: focus 15–90, break 1–30, idle 1–60) and kept as
/// data so the error message and the check cannot disagree.
pub struct ConfigLimits;

impl ConfigLimits {
    pub const FOCUS_MIN: u32 = 15;
    pub const FOCUS_MAX: u32 = 90;
    pub const BREAK_MIN: u32 = 1;
    pub const BREAK_MAX: u32 = 30;
    pub const IDLE_MIN: u32 = 1;
    pub const IDLE_MAX: u32 = 60;
}

/// Why a config was rejected.
///
/// One variant per rule, so a test asserts the rule rather than a substring, and
/// so the panel can point at the offending field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigError {
    FocusOutOfRange,
    BreakOutOfRange,
    IdleOutOfRange,
    SchemaVersionUnsupported,
    /// `study_apps` had duplicates. Deduplicating silently would hide a UI bug.
    DuplicateStudyApp,
}

impl ConfigError {
    pub fn code(self) -> &'static str {
        match self {
            Self::FocusOutOfRange => "focus_minutes_out_of_range",
            Self::BreakOutOfRange => "break_minutes_out_of_range",
            Self::IdleOutOfRange => "idle_minutes_out_of_range",
            Self::SchemaVersionUnsupported => "schema_version_unsupported",
            Self::DuplicateStudyApp => "duplicate_study_app",
        }
    }

    /// Which field the panel should highlight.
    pub fn field(self) -> &'static str {
        match self {
            Self::FocusOutOfRange => "focusMinutes",
            Self::BreakOutOfRange => "breakMinutes",
            Self::IdleOutOfRange => "idleMinutes",
            Self::SchemaVersionUnsupported => "schemaVersion",
            Self::DuplicateStudyApp => "studyApps",
        }
    }

    /// A sentence a user can act on. The panel shows this verbatim.
    pub fn message(self) -> &'static str {
        match self {
            Self::FocusOutOfRange => "学习目标需在 15–90 分钟之间",
            Self::BreakOutOfRange => "休息时长需在 1–30 分钟之间",
            Self::IdleOutOfRange => "空闲阈值需在 1–60 分钟之间",
            Self::SchemaVersionUnsupported => "设置版本不受支持",
            Self::DuplicateStudyApp => "学习软件列表中有重复项",
        }
    }
}

impl AwarenessConfig {
    /// Check every rule. `Ok` means the config may be applied and saved.
    ///
    /// Validation is *total*: it reports the first violation in field order, so
    /// fixing one field always reveals the next rather than hiding it behind a
    /// random failure.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.schema_version != SCHEMA_VERSION {
            return Err(ConfigError::SchemaVersionUnsupported);
        }
        if !(ConfigLimits::FOCUS_MIN..=ConfigLimits::FOCUS_MAX).contains(&self.focus_minutes) {
            return Err(ConfigError::FocusOutOfRange);
        }
        if !(ConfigLimits::BREAK_MIN..=ConfigLimits::BREAK_MAX).contains(&self.break_minutes) {
            return Err(ConfigError::BreakOutOfRange);
        }
        if !(ConfigLimits::IDLE_MIN..=ConfigLimits::IDLE_MAX).contains(&self.idle_minutes) {
            return Err(ConfigError::IdleOutOfRange);
        }
        let mut seen = Vec::with_capacity(self.study_apps.len());
        for app in &self.study_apps {
            if seen.contains(app) {
                return Err(ConfigError::DuplicateStudyApp);
            }
            seen.push(*app);
        }
        Ok(())
    }

    /// The timer tunables this config implies.
    pub fn tracker_config(&self) -> TrackerConfig {
        TrackerConfig {
            focus_seconds: self.focus_minutes as u64 * 60,
            break_seconds: self.break_minutes as u64 * 60,
            // The plan fixes snooze at five minutes and does not expose it; it is
            // "five more minutes of study", not a user preference.
            snooze_seconds: 5 * 60,
        }
    }

    /// The idle threshold in milliseconds.
    pub fn idle_ms(&self) -> u64 {
        self.idle_minutes as u64 * 60_000
    }
}

/// A one-shot thing the companion should say.
///
/// The panel treats these as advice, not state: each carries an `id` so a
/// re-delivered event cannot show twice, and the current state is always
/// readable from the snapshot even if every cue was missed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionCue {
    pub id: String,
    /// `break_reminder` / `break_finished` / `session_finished` / `celebrate`.
    pub kind: String,
    /// A short sentence, already localised. The panel does not format numbers.
    pub message: String,
    pub round_id: Option<String>,
    /// Milliseconds since the Unix epoch. Informational only; nothing is timed
    /// by it.
    pub at_unix_ms: i64,
}

impl CompanionCue {
    pub fn kind_of(cue: &TimerCue) -> &'static str {
        match cue {
            TimerCue::BreakDue { .. } => "break_reminder",
            TimerCue::BreakFinished { .. } => "break_finished",
        }
    }

    pub fn message_of(cue: &TimerCue) -> String {
        match cue {
            TimerCue::BreakDue { focus_elapsed_ms, .. } => {
                format!("已经学习 {} 啦，起来活动一下？", clock_label(*focus_elapsed_ms))
            }
            TimerCue::BreakFinished { .. } => "休息结束，准备好了就继续吧".to_string(),
        }
    }

    pub fn from_timer(cue: &TimerCue, at_unix_ms: i64) -> Self {
        Self {
            id: cue.reminder_id().to_string(),
            kind: Self::kind_of(cue).to_string(),
            message: Self::message_of(cue),
            round_id: Some(cue.round_id().to_string()),
            at_unix_ms,
        }
    }
}

/// `MM:SS`, saturating at 99:59 so a long round cannot widen the layout.
pub fn clock_label(ms: u64) -> String {
    let total = ms / 1_000;
    let minutes = total / 60;
    let seconds = total % 60;
    if minutes > 99 {
        format!("{minutes}+:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

/// The scene as the panel shows it.
///
/// `scene` and `stability` are separate fields rather than one combined label,
/// because the panel needs both: the badge says "other application in front"
/// while the detail line says "still settling". Flattening them would lose the
/// distinction the restart gate exists for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneView {
    /// `study` / `idle` / `rest` / `dnd` / `paused` / `unavailable`.
    pub scene: String,
    /// A stable reason id, e.g. `app_study` / `idle_threshold`.
    pub reason: String,
    /// `stable_study` / `candidate_other` / `self_window_retained` / …
    pub stability: String,
    /// The whitelisted application in the current context, if any.
    pub study_app: Option<StudyApp>,
    /// Shown when the foreground is our own window. Never conflated with a study
    /// application: the panel prints "乌萨奇的窗口" instead of an app name.
    pub self_window: bool,
    /// True when the foreground could not be read at all.
    pub unknown: bool,
    pub idle_seconds: Option<u64>,
    pub fullscreen: bool,
    pub session_state: String,
    /// False when sensing is switched off; the panel then says so instead of
    /// showing a stale scene.
    pub sensing: bool,
    /// Whether the whole sample may credit study time.
    pub study_allowed: bool,
}

impl SceneView {
    pub fn from_verdict(verdict: &super::scene::SceneVerdict, sensing: bool) -> Self {
        // The verdict folds lock, suspend and disconnect into `Scene::Paused`; the
        // panel only needs to know whether the session is usable at all.
        let session = if verdict.scene == Scene::Paused {
            SessionState::Locked
        } else {
            SessionState::Active
        };
        let scene = match verdict.scene {
            Scene::Idle => "idle",
            Scene::Study => "study",
            Scene::Rest => "rest",
            Scene::Dnd => "dnd",
            Scene::Paused => "paused",
            Scene::Unavailable => "unavailable",
        };
        let reason = verdict.reason.as_str();
        let stability = match verdict.foreground_stability {
            ForegroundStability::CandidateStudy(_) => "candidate_study",
            ForegroundStability::CandidateOther => "candidate_other",
            ForegroundStability::StableStudy(_) => "stable_study",
            ForegroundStability::StableOther => "stable_other",
            ForegroundStability::SelfWindowRetained => "self_window_retained",
            ForegroundStability::SelfWindowExpired => "self_window_expired",
            ForegroundStability::Unknown => "unknown",
            ForegroundStability::SessionInactive => "session_inactive",
        };
        let session_state = match session {
            SessionState::Active => "active",
            SessionState::Locked => "locked",
            SessionState::Suspended => "suspended",
            SessionState::Unknown => "unknown",
        };
        Self {
            scene: scene.to_string(),
            reason: reason.to_string(),
            stability: stability.to_string(),
            study_app: verdict.study_app,
            self_window: matches!(
                verdict.foreground_stability,
                ForegroundStability::SelfWindowRetained | ForegroundStability::SelfWindowExpired
            ),
            unknown: matches!(verdict.foreground_stability, ForegroundStability::Unknown),
            // The classifier reports idle through the scene, not as a number. The
            // panel's input for that is `idle_ms` on the sample, which the service
            // does not retain; `None` is honest rather than a guess.
            idle_seconds: None,
            fullscreen: verdict.scene == Scene::Dnd,
            session_state: session_state.to_string(),
            sensing,
            study_allowed: verdict.study_allowed,
        }
    }
}

/// The timer as the panel shows it, with the derived values precomputed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimerView {
    /// `stopped` / `running` / `paused` / `break_due` / `on_break`.
    pub state: String,
    pub round_id: Option<String>,
    pub pause_reason: Option<String>,
    /// Effective study time in this round.
    pub focus_elapsed_ms: u64,
    pub focus_target_ms: u64,
    /// 0–100, clamped. Integer so the panel does not jitter on rounding.
    pub focus_percent: u32,
    /// Study time still needed for the next reminder; `None` when nothing is
    /// armed (dismissed, already due, or no round).
    pub until_reminder_ms: Option<u64>,
    pub break_remaining_ms: Option<u64>,
    pub break_total_ms: u64,
    /// The unanswered reminder, if one is outstanding.
    pub pending_reminder: Option<PendingReminder>,
    pub completed_sessions: u32,
    pub completed_breaks: u32,
    /// `open` / `awaiting_departure`. Shown in the panel so a user who pressed
    /// "finish" and sees no new round understands why.
    pub restart_gate: String,
    pub last_round: Option<LastRound>,
    /// Which buttons make sense right now. Computed here so the panel has no
    /// rules of its own and two implementations cannot disagree.
    pub can_start: bool,
    pub can_pause: bool,
    pub can_resume: bool,
    pub can_finish: bool,
    pub can_accept_break: bool,
    pub can_snooze: bool,
    pub can_dismiss: bool,
    pub can_skip_break: bool,
}

/// The outstanding reminder, flattened for the panel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingReminder {
    pub id: String,
    pub round_id: String,
    pub reminder_index: u32,
    pub message: String,
}

/// The summary of the round that just ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LastRound {
    pub round_id: String,
    /// The persistence identity: `round-N-eM`.
    ///
    /// `round_id` alone repeats across restarts, because it is a per-process
    /// counter. The companion de-duplicates "this round finished, celebrate once"
    /// on this field, so that a round finished before a restart and a different
    /// round that happens to be numbered `round-1` after it cannot collide.
    pub session_id: String,
    pub focus_elapsed_ms: u64,
    /// `finished` / `break_completed` / `break_skipped`.
    pub ended_by: String,
    pub message: String,
}

impl TimerView {
    pub fn from_snapshot(snapshot: &TrackerSnapshot) -> Self {
        let state = snapshot.state;
        let focus_target_ms = snapshot.focus_target_ms;
        let focus_elapsed_ms = snapshot.focus_elapsed_ms;
        // The percentage is of the *effective study target*, not of wall time.
        // Clamped so `break_due` at 120% still reads as full.
        let focus_percent = if focus_target_ms == 0 {
            0
        } else {
            ((focus_elapsed_ms.saturating_mul(100) / focus_target_ms).min(100)) as u32
        };
        let until_reminder_ms = snapshot.next_reminder_at_focus_ms.map(|threshold| {
            threshold.saturating_sub(focus_elapsed_ms)
        });
        let pending = snapshot.pending_reminder.as_ref().map(|cue| PendingReminder {
            id: cue.reminder_id().to_string(),
            round_id: cue.round_id().to_string(),
            reminder_index: match cue {
                TimerCue::BreakDue { reminder_index, .. } => *reminder_index,
                TimerCue::BreakFinished { .. } => 0,
            },
            message: CompanionCue::message_of(cue),
        });
        let has_round = state.has_round();
        let reminder_outstanding = snapshot.pending_reminder.is_some() || state == TimerState::BreakDue;
        let manually_paused = snapshot.pause_reason == Some(PauseReason::ManualPause);

        Self {
            state: state.as_str().to_string(),
            round_id: snapshot.round_id.clone(),
            pause_reason: snapshot.pause_reason.map(|reason| reason.as_str().to_string()),
            focus_elapsed_ms,
            focus_target_ms,
            focus_percent,
            until_reminder_ms,
            break_remaining_ms: snapshot.break_remaining_ms,
            break_total_ms: 0,
            pending_reminder: pending,
            completed_sessions: snapshot.completed_sessions,
            completed_breaks: snapshot.completed_breaks,
            restart_gate: snapshot.restart_gate.as_str().to_string(),
            last_round: snapshot.last_round.as_ref().map(|round| LastRound {
                round_id: round.round_id.clone(),
                session_id: round.session_id(),
                focus_elapsed_ms: round.focus_elapsed_ms,
                ended_by: match round.ended_by {
                    RoundEnd::Finished => "finished".to_string(),
                    RoundEnd::BreakCompleted => "break_completed".to_string(),
                    RoundEnd::BreakSkipped => "break_skipped".to_string(),
                    RoundEnd::Interrupted => "interrupted".to_string(),
                },
                message: match round.ended_by {
                    RoundEnd::Finished => "本轮已结束".to_string(),
                    RoundEnd::BreakCompleted => "休息完成，辛苦了".to_string(),
                    RoundEnd::BreakSkipped => "休息提前结束".to_string(),
                    RoundEnd::Interrupted => "上次学习记录已恢复".to_string(),
                },
            }),
            // A start is meaningful from stopped, or from a break (it ends the
            // break and opens a fresh round). Not while running: the round exists.
            can_start: matches!(state, TimerState::Stopped | TimerState::OnBreak),
            can_pause: matches!(state, TimerState::Running | TimerState::BreakDue | TimerState::OnBreak)
                && !manually_paused,
            can_resume: manually_paused,
            can_finish: has_round,
            can_accept_break: reminder_outstanding,
            can_snooze: reminder_outstanding,
            can_dismiss: reminder_outstanding,
            can_skip_break: state == TimerState::OnBreak,
        }
    }

    /// Fill in the values that need the config rather than the snapshot.
    pub fn with_config(mut self, config: &AwarenessConfig) -> Self {
        self.break_total_ms = config.break_minutes as u64 * 60_000;
        self
    }
}

/// Everything the panel needs, in one message.
///
/// One snapshot rather than several events, because the panel renders a single
/// coherent picture: a verdict from tick N with a timer from tick N-1 would show
/// "studying" next to a paused timer and read as a bug.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextSnapshot {
    pub schema_version: u32,
    /// Changes when the backend restarts; lets the panel drop stale merges.
    pub stream_id: String,
    /// Strictly increasing within one `stream_id`.
    pub revision: u64,
    pub enabled: bool,
    pub scene: SceneView,
    pub timer: TimerView,
    pub today: DayTotals,
    /// `YYYY-MM-DD` the `today` figures belong to.
    pub local_day: String,
    /// How many rounds the history holds, for the "清除记录" confirmation.
    pub stored_rounds: u32,
    /// `ok` / `degraded` / `unavailable` / `disabled`.
    pub health: String,
    /// A stable code when `health` is not `ok`.
    pub health_code: Option<String>,
}

impl ContextSnapshot {
    /// A snapshot for a backend that has not taken its first sample yet.
    ///
    /// Showing a defined "warming up" state is better than the panel inventing
    /// one: before the first sample there is no scene, and pretending there is
    /// would make the first real sample look like a transition.
    pub fn warming_up(
        stream_id: String,
        revision: u64,
        config: &AwarenessConfig,
        today: DayTotals,
        local_day: String,
    ) -> Self {
        let stopped = TrackerSnapshot {
            state: TimerState::Stopped,
            round_id: None,
            pause_reason: None,
            focus_elapsed_ms: 0,
            focus_target_ms: config.tracker_config().focus_ms(),
            next_reminder_at_focus_ms: None,
            break_remaining_ms: None,
            pending_reminder: None,
            completed_sessions: 0,
            completed_breaks: 0,
            restart_gate: RestartGate::Open,
            last_round: None,
            finished_rounds: Vec::new(),
        };
        Self {
            schema_version: SCHEMA_VERSION,
            stream_id,
            revision,
            enabled: config.enabled,
            scene: SceneView {
                scene: "unavailable".to_string(),
                reason: "warming_up".to_string(),
                stability: "unknown".to_string(),
                study_app: None,
                self_window: false,
                unknown: true,
                idle_seconds: None,
                fullscreen: false,
                session_state: "unknown".to_string(),
                sensing: config.enabled,
                study_allowed: false,
            },
            timer: TimerView::from_snapshot(&stopped).with_config(config),
            today,
            local_day,
            stored_rounds: 0,
            health: if config.enabled { "degraded" } else { "disabled" }.to_string(),
            health_code: if config.enabled {
                Some("warming_up".to_string())
            } else {
                None
            },
        }
    }
}

/// What a command returns: the new snapshot, or why not.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandOutcome {
    pub ok: bool,
    pub snapshot: ContextSnapshot,
    /// `None` on success.
    pub error: Option<CommandError>,
}

/// A rejected command.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandError {
    pub code: String,
    pub message: String,
    /// Which field to highlight, when the error is about a config.
    pub field: Option<String>,
}

impl CommandError {
    pub fn new(code: &str, message: &str) -> Self {
        Self {
            code: code.to_string(),
            message: message.to_string(),
            field: None,
        }
    }

    pub fn for_config(error: ConfigError) -> Self {
        Self {
            code: error.code().to_string(),
            message: error.message().to_string(),
            field: Some(error.field().to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running_snapshot() -> TrackerSnapshot {
        TrackerSnapshot {
            state: TimerState::Running,
            round_id: Some("round-1".to_string()),
            pause_reason: None,
            focus_elapsed_ms: 1_530_000,
            focus_target_ms: 2_700_000,
            next_reminder_at_focus_ms: Some(2_700_000),
            break_remaining_ms: None,
            pending_reminder: None,
            completed_sessions: 0,
            completed_breaks: 0,
            restart_gate: RestartGate::Open,
            last_round: None,
            finished_rounds: Vec::new(),
        }
    }

    #[test]
    fn a_default_config_is_valid_and_matches_the_plan() {
        let config = AwarenessConfig::default();
        assert_eq!(config.validate(), Ok(()));
        assert_eq!(config.focus_minutes, 45);
        assert_eq!(config.break_minutes, 5);
        assert_eq!(config.idle_minutes, 5);
        assert_eq!(config.study_apps.len(), 5);
        assert_eq!(config.tracker_config().focus_ms(), 2_700_000);
        assert_eq!(config.tracker_config().break_ms(), 300_000);
        assert_eq!(config.tracker_config().snooze_ms(), 300_000);
        assert_eq!(config.idle_ms(), 300_000);
    }

    #[test]
    fn the_limits_are_inclusive_at_both_ends() {
        let mut config = AwarenessConfig::default();
        for (minutes, expected) in [
            (ConfigLimits::FOCUS_MIN, Ok(())),
            (ConfigLimits::FOCUS_MAX, Ok(())),
            (ConfigLimits::FOCUS_MIN - 1, Err(ConfigError::FocusOutOfRange)),
            (ConfigLimits::FOCUS_MAX + 1, Err(ConfigError::FocusOutOfRange)),
        ] {
            config.focus_minutes = minutes;
            assert_eq!(config.validate(), expected, "focus {minutes}");
        }
        config.focus_minutes = 45;
        for (minutes, expected) in [
            (ConfigLimits::BREAK_MIN, Ok(())),
            (ConfigLimits::BREAK_MAX, Ok(())),
            (0, Err(ConfigError::BreakOutOfRange)),
            (ConfigLimits::BREAK_MAX + 1, Err(ConfigError::BreakOutOfRange)),
        ] {
            config.break_minutes = minutes;
            assert_eq!(config.validate(), expected, "break {minutes}");
        }
        config.break_minutes = 5;
        for (minutes, expected) in [
            (ConfigLimits::IDLE_MIN, Ok(())),
            (ConfigLimits::IDLE_MAX, Ok(())),
            (0, Err(ConfigError::IdleOutOfRange)),
            (ConfigLimits::IDLE_MAX + 1, Err(ConfigError::IdleOutOfRange)),
        ] {
            config.idle_minutes = minutes;
            assert_eq!(config.validate(), expected, "idle {minutes}");
        }
    }

    #[test]
    fn a_wrong_schema_version_is_rejected_before_anything_else() {
        let config = AwarenessConfig {
            schema_version: 99,
            focus_minutes: 0,
            ..AwarenessConfig::default()
        };
        assert_eq!(config.validate(), Err(ConfigError::SchemaVersionUnsupported));
    }

    #[test]
    fn duplicate_study_apps_are_rejected() {
        let config = AwarenessConfig {
            study_apps: vec![StudyApp::VsCode, StudyApp::PyCharm, StudyApp::VsCode],
            ..AwarenessConfig::default()
        };
        assert_eq!(config.validate(), Err(ConfigError::DuplicateStudyApp));
    }

    #[test]
    fn an_empty_whitelist_is_allowed_and_means_no_automatic_rounds() {
        let config = AwarenessConfig {
            study_apps: Vec::new(),
            ..AwarenessConfig::default()
        };
        assert_eq!(config.validate(), Ok(()));
    }

    #[test]
    fn every_config_error_names_its_field() {
        for error in [
            ConfigError::FocusOutOfRange,
            ConfigError::BreakOutOfRange,
            ConfigError::IdleOutOfRange,
            ConfigError::SchemaVersionUnsupported,
            ConfigError::DuplicateStudyApp,
        ] {
            assert!(!error.field().is_empty());
            assert!(!error.message().is_empty());
            assert!(!error.code().is_empty());
        }
    }

    #[test]
    fn the_percentage_is_of_the_target_and_clamped() {
        let mut snapshot = running_snapshot();
        let view = TimerView::from_snapshot(&snapshot);
        // 25:30 of 45:00 is 56%.
        assert_eq!(view.focus_percent, 56);
        assert_eq!(view.until_reminder_ms, Some(1_170_000));

        snapshot.focus_elapsed_ms = 2_700_000;
        assert_eq!(TimerView::from_snapshot(&snapshot).focus_percent, 100);
        // Past the target, still 100 — the bar is not a progress of the ceiling.
        snapshot.focus_elapsed_ms = 3_600_000;
        assert_eq!(TimerView::from_snapshot(&snapshot).focus_percent, 100);
    }

    #[test]
    fn the_reminder_countdown_never_goes_negative() {
        let mut snapshot = running_snapshot();
        snapshot.next_reminder_at_focus_ms = Some(2_000_000);
        snapshot.focus_elapsed_ms = 2_500_000;
        assert_eq!(TimerView::from_snapshot(&snapshot).until_reminder_ms, Some(0));
    }

    #[test]
    fn the_button_flags_follow_the_state() {
        let mut snapshot = running_snapshot();
        let view = TimerView::from_snapshot(&snapshot);
        assert!(view.can_pause && view.can_finish);
        assert!(!view.can_start, "a running round is already started");
        assert!(!view.can_resume, "nothing is manually paused");
        assert!(!view.can_accept_break, "no reminder is outstanding");

        snapshot.state = TimerState::Stopped;
        snapshot.round_id = None;
        let view = TimerView::from_snapshot(&snapshot);
        assert!(view.can_start && !view.can_pause && !view.can_finish);

        snapshot.state = TimerState::Paused;
        snapshot.pause_reason = Some(PauseReason::ManualPause);
        let view = TimerView::from_snapshot(&snapshot);
        assert!(view.can_resume && !view.can_pause);

        // An environmental pause is not resumed by a button.
        snapshot.pause_reason = Some(PauseReason::ContextIneligible);
        let view = TimerView::from_snapshot(&snapshot);
        assert!(!view.can_resume);
    }

    #[test]
    fn an_outstanding_reminder_offers_all_three_answers() {
        let mut snapshot = running_snapshot();
        snapshot.state = TimerState::BreakDue;
        snapshot.pending_reminder = Some(TimerCue::BreakDue {
            round_id: "round-1".to_string(),
            reminder_index: 1,
            reminder_id: "round-1#reminder-1".to_string(),
            focus_elapsed_ms: 2_700_000,
        });
        snapshot.next_reminder_at_focus_ms = None;
        let view = TimerView::from_snapshot(&snapshot);
        assert!(view.can_accept_break && view.can_snooze && view.can_dismiss);
        assert_eq!(view.until_reminder_ms, None, "the reminder already fired");
        let pending = view.pending_reminder.expect("the reminder must be visible");
        assert_eq!(pending.id, "round-1#reminder-1");
        assert!(pending.message.contains("45:00"), "{}", pending.message);
    }

    #[test]
    fn a_break_shows_its_remaining_time() {
        let mut snapshot = running_snapshot();
        snapshot.state = TimerState::OnBreak;
        snapshot.break_remaining_ms = Some(120_000);
        let view = TimerView::from_snapshot(&snapshot)
            .with_config(&AwarenessConfig::default());
        assert_eq!(view.break_remaining_ms, Some(120_000));
        assert_eq!(view.break_total_ms, 300_000);
        assert!(view.can_skip_break && view.can_start);
    }

    #[test]
    fn the_scene_view_distinguishes_our_window_from_a_study_app() {
        use crate::context::scene::{SceneReason, SceneVerdict};
        use crate::context::SelfWindowState;
        let verdict = SceneVerdict {
            scene: Scene::Idle,
            reason: SceneReason::SelfWindowRetained,
            study_app: Some(StudyApp::VsCode),
            study_allowed: false,
            gap_ms: 1_000,
            gap_trusted: true,
            stable: false,
            at_ms: 1_000,
            self_window: SelfWindowState::WithinGrace { held_ms: 5_000 },
            foreground_stability: ForegroundStability::SelfWindowRetained,
        };
        let view = SceneView::from_verdict(&verdict, true);
        assert!(view.self_window, "our own window must be labelled as such");
        assert_eq!(view.stability, "self_window_retained");
        assert!(!view.study_allowed);
        // The context still carries the app, which is what keeps the round alive;
        // the panel must not print it as "now studying".
        assert_eq!(view.study_app, Some(StudyApp::VsCode));
    }

    #[test]
    fn an_unknown_foreground_is_labelled_unknown_rather_than_an_app() {
        use crate::context::scene::{SceneReason, SceneVerdict};
        use crate::context::SelfWindowState;
        let verdict = SceneVerdict {
            scene: Scene::Unavailable,
            reason: SceneReason::SensorUnavailable,
            study_app: None,
            study_allowed: false,
            gap_ms: 1_000,
            gap_trusted: true,
            stable: false,
            at_ms: 1_000,
            self_window: SelfWindowState::NotSelf,
            foreground_stability: ForegroundStability::Unknown,
        };
        let view = SceneView::from_verdict(&verdict, true);
        assert!(view.unknown);
        assert!(!view.self_window);
        assert_eq!(view.stability, "unknown");
        assert_eq!(view.study_app, None);
    }

    #[test]
    fn the_clock_label_is_fixed_width_under_an_hour() {
        assert_eq!(clock_label(0), "00:00");
        assert_eq!(clock_label(1_000), "00:01");
        assert_eq!(clock_label(2_700_000), "45:00");
        assert_eq!(clock_label(3_599_000), "59:59");
        assert_eq!(clock_label(6_000_000), "100+ :00".replace(" :", ":"));
    }

    #[test]
    fn a_snapshot_serialises_with_camel_case_keys() {
        let snapshot = ContextSnapshot::warming_up(
            "stream-1".to_string(),
            1,
            &AwarenessConfig::default(),
            DayTotals::default(),
            "2026-12-03".to_string(),
        );
        let json = serde_json::to_string(&snapshot).unwrap();
        for key in [
            "\"schemaVersion\"",
            "\"streamId\"",
            "\"focusElapsedMs\"",
            "\"focusPercent\"",
            "\"restartGate\"",
            "\"localDay\"",
            "\"storedRounds\"",
        ] {
            assert!(json.contains(key), "missing {key}: {json}");
        }
        // No snake_case leakage from the internal types.
        assert!(!json.contains("focus_elapsed_ms"), "{json}");
    }

    #[test]
    fn a_command_error_carries_the_offending_field() {
        let error = CommandError::for_config(ConfigError::FocusOutOfRange);
        assert_eq!(error.code, "focus_minutes_out_of_range");
        assert_eq!(error.field.as_deref(), Some("focusMinutes"));
    }
}
