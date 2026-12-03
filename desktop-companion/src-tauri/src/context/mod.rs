//! Foreground context sensing.
//!
//! ## What this layer observes
//!
//! Only three things, all of them metadata about the *window in front*:
//!
//! * the executable basename of the process that owns the foreground window,
//! * how long since the last user input (idle time),
//! * whether that window covers its monitor completely.
//!
//! ## What it deliberately never touches
//!
//! No screen capture, no window titles, no document paths, no file or source
//! contents, no keystrokes, no clipboard, and no network. The executable
//! basename is reduced from the full image path before it leaves the sensor, so
//! an account name embedded in a directory can never be recorded. Nothing here
//! is persisted or uploaded; a sample lives in memory and is replaced by the
//! next one.

pub mod awareness;
pub mod clock;
mod history;
pub mod ipc;
#[cfg(windows)]
mod lifecycle;
mod mock;
mod scene;
mod self_window;
mod service;
mod settings;
mod study;
mod tracker;
#[cfg(windows)]
mod win32;
#[cfg(windows)]
mod windows_source;

pub use awareness::{AwarenessCounters, AwarenessState, BackendEvent, Health, UiCommand};
pub use clock::{Clock, MockClock, SystemClock};
pub use history::{
    default_history_path, DayTotals, HistoryError, RoundRecord, StoredRound, StudyHistory,
};
#[cfg(windows)]
pub use lifecycle::{LifecycleHealth, LifecycleMonitor, TimedSessionEvent};
pub use mock::MockContextSource;
pub use scene::{
    ForegroundStability, Scene, SceneClassifier, SceneConfig, SceneReason, SceneVerdict,
    SessionEvent,
};
pub use self_window::{ContextConfig, GreetingGate, SelfWindowGrace, SelfWindowState};
pub use tracker::{
    FinishedRound, PauseReason, RestartGate, RoundEnd, StudyTracker, TimerCue, TimerState,
    TrackerCommand, TrackerConfig, TrackerInput, TrackerSnapshot,
};
pub use service::{ContextService, ServiceSnapshot, ServiceStats, StartOutcome, TimedCue};
pub use settings::{LoadOutcome, SaveError, SettingsStore};
pub use study::StudyApp;
#[cfg(windows)]
pub use win32::Rect;
#[cfg(windows)]
pub use windows_source::{
    ensure_dpi_aware, process_basename, window_geometry, ForcedSceneSource, ForegroundRead,
    WindowGeometry, WindowsContextSource,
};

use serde::{Deserialize, Serialize};

/// What the user is looking at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "app", rename_all = "snake_case")]
pub enum Foreground {
    /// A whitelisted study application owns the foreground window.
    Study(StudyApp),
    /// Our own window is in front. Treated as "not studying", but separately
    /// identifiable so the interaction system can avoid nagging itself.
    SelfWindow,
    /// Any other application is in front.
    Other,
    /// The foreground window could not be determined: no window, a different
    /// desktop, or a process that refuses `PROCESS_QUERY_LIMITED_INFORMATION`.
    Unknown,
}

impl Foreground {
    pub fn study_app(self) -> Option<StudyApp> {
        match self {
            Self::Study(app) => Some(app),
            _ => None,
        }
    }

    pub fn is_study(self) -> bool {
        matches!(self, Self::Study(_))
    }
}

/// Session-wide availability.
///
/// Day 1 only ever produces [`SessionState::Active`] and [`SessionState::Unknown`];
/// the variants exist so the sensor contract does not have to change when the
/// lock/suspend watcher lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    Active,
    Locked,
    Suspended,
    Unknown,
}

/// One instant of context.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextSample {
    /// Monotonic timestamp from the injected clock.
    pub at_ms: u64,
    /// Local calendar day at sampling time, `YYYY-MM-DD`.
    pub local_day: String,
    pub foreground: Foreground,
    /// Executable basename of the foreground process, when one was readable.
    ///
    /// Kept for diagnosing alias mismatches ("why wasn't this recognised?").
    /// It is a file name, never a full path.
    pub exe: Option<String>,
    /// Milliseconds since the last keyboard or mouse input.
    pub idle_ms: u64,
    /// False when the idle counter could not be read.
    ///
    /// An unreadable counter must not be read as "active": that would credit
    /// study time nobody was present for. The classifier treats an unknown
    /// idle value as a reason to stop accruing, not as evidence of activity.
    #[serde(default = "idle_known_default")]
    pub idle_known: bool,
    /// True when the foreground window covers its monitor with no remainder.
    pub fullscreen: bool,
    pub session: SessionState,
}

fn idle_known_default() -> bool {
    true
}

impl ContextSample {
    /// A sample with nothing known; used as the neutral value before the first
    /// real reading and when a mock runs out of scripted steps.
    pub fn empty() -> Self {
        Self {
            at_ms: 0,
            local_day: String::new(),
            foreground: Foreground::Unknown,
            exe: None,
            idle_ms: 0,
            idle_known: false,
            fullscreen: false,
            session: SessionState::Unknown,
        }
    }

    /// Convenience constructor for tests: a study sample on an active session.
    pub fn studying(clock: &dyn Clock, app: StudyApp) -> Self {
        Self {
            at_ms: clock.monotonic_ms(),
            local_day: clock.local_day(),
            foreground: Foreground::Study(app),
            exe: app.exe_names().first().map(|name| (*name).to_string()),
            idle_ms: 0,
            idle_known: true,
            fullscreen: false,
            session: SessionState::Active,
        }
    }

    /// Convenience constructor for tests: anything that is not studying.
    pub fn on(clock: &dyn Clock, foreground: Foreground) -> Self {
        Self {
            at_ms: clock.monotonic_ms(),
            local_day: clock.local_day(),
            foreground,
            exe: None,
            idle_ms: 0,
            idle_known: true,
            fullscreen: false,
            session: SessionState::Active,
        }
    }

    pub fn with_idle_ms(mut self, idle_ms: u64) -> Self {
        self.idle_ms = idle_ms;
        self
    }

    /// Mark the idle reading as unreadable, which stops accrual rather than
    /// looking like a user who has been typing.
    pub fn with_idle_unknown(mut self, idle_ms: u64) -> Self {
        self.idle_ms = idle_ms;
        self.idle_known = false;
        self
    }

    pub fn with_session(mut self, session: SessionState) -> Self {
        self.session = session;
        self
    }

    pub fn with_fullscreen(mut self, fullscreen: bool) -> Self {
        self.fullscreen = fullscreen;
        self
    }
}

/// Produces [`ContextSample`]s.
///
/// Both the real Windows sensor and the scripted mock implement this, so the
/// rules built on top of it can be tested without a desktop session.
pub trait ContextSource {
    fn sample(&mut self) -> ContextSample;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn study_samples_carry_the_app_and_its_exe() {
        let clock = MockClock::at_midnight("2026-12-05");
        let sample = ContextSample::studying(&clock, StudyApp::PyCharm);
        assert_eq!(sample.foreground, Foreground::Study(StudyApp::PyCharm));
        assert_eq!(sample.foreground.study_app(), Some(StudyApp::PyCharm));
        assert!(sample.foreground.is_study());
        assert_eq!(sample.exe.as_deref(), Some("pycharm64.exe"));
        assert_eq!(sample.session, SessionState::Active);
        assert_eq!(sample.local_day, "2026-12-05");
    }

    #[test]
    fn non_study_foregrounds_report_no_app() {
        for foreground in [Foreground::Other, Foreground::SelfWindow, Foreground::Unknown] {
            assert!(!foreground.is_study());
            assert_eq!(foreground.study_app(), None);
        }
    }

    #[test]
    fn empty_sample_is_unknown_everywhere() {
        let sample = ContextSample::empty();
        assert_eq!(sample.foreground, Foreground::Unknown);
        assert_eq!(sample.session, SessionState::Unknown);
        assert_eq!(sample.exe, None);
        assert_eq!(sample.at_ms, 0);
    }

    #[test]
    fn samples_serialise_without_leaking_a_path() {
        let clock = MockClock::at_midnight("2026-12-05");
        let sample = ContextSample::studying(&clock, StudyApp::VsCode)
            .with_idle_ms(1234)
            .with_fullscreen(true);
        let json = serde_json::to_string(&sample).unwrap();
        assert!(json.contains("\"kind\":\"study\""), "{json}");
        assert!(json.contains("\"app\":\"vscode\""), "{json}");
        assert!(json.contains("\"idleMs\":1234"), "{json}");
        assert!(json.contains("\"fullscreen\":true"), "{json}");
        assert!(!json.contains("\\\\"), "no path separators: {json}");
    }
}
