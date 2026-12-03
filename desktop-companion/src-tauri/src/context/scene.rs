//! Scene classification.
//!
//! Turns a stream of [`ContextSample`]s into one [`Scene`] at a time. This layer
//! answers "what is happening right now, and may study time accrue?" — it does
//! **not** count anything. The 45-minute round, the break timer and the daily
//! record all sit above it.
//!
//! ## Rules, and where each one lives
//!
//! | Rule | Mechanism |
//! |---|---|
//! | A whitelisted app must hold the foreground for 10 s | [`SceneClassifier::candidate`] |
//! | Switching between whitelisted apps keeps the context | `stable` is not cleared |
//! | Any other app suspends auto-study immediately | no debounce on the way out |
//! | Our own window may hold the context for 30 s | [`SelfWindowGrace`] |
//! | Pet interaction time is never credited | `study_allowed = false` while self |
//! | 300 s of input idle means rest | [`SceneConfig::idle_rest_seconds`] |
//! | Fullscreen means do-not-disturb at once | `fullscreen` on the sample |
//! | Leaving fullscreen needs 2 quiet samples | [`SceneConfig::dnd_exit_samples`] |
//! | Lock / suspend / disconnect pause at once | [`Self::on_session_event`] |
//! | Resuming needs a fresh sample | [`Self::on_session_event`] |
//! | Unknown, stale or failed samples never backfill | [`SceneVerdict::accruable_ms`] |
//!
//! ## Why the ordering matters
//!
//! The priority order is the one in the plan document, top first:
//! session state, then do-not-disturb, then rest, then self window, then the
//! study app, then idle. A guard that comes earlier wins, so a locked session
//! cannot be reported as studying no matter what the foreground says.

use serde::{Deserialize, Serialize};

use super::{
    ContextConfig, ContextSample, Foreground, SelfWindowGrace, SelfWindowState, SessionState,
    StudyApp,
};

/// The persistent companion mode decided by the environment.
///
/// `Rest` is automatic (the user went away); a user-initiated break is a
/// different concept and belongs to the timing layer, not here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scene {
    /// Nothing qualifying is in front. The companion is simply present.
    Idle,
    /// A whitelisted study application has held the foreground long enough.
    Study,
    /// Input has been idle past the threshold. Study accrual stops.
    Rest,
    /// A window covers the whole monitor. No reminders, no accrual.
    Dnd,
    /// The session is locked, suspended or disconnected.
    Paused,
    /// The sensor could not produce a trustworthy reading.
    Unavailable,
}

impl Scene {
    /// Whether time in this scene may ever count as study.
    ///
    /// `Study` is the only scene that can, and even then only when the sample
    /// itself is trustworthy — see [`SceneVerdict::study_allowed`].
    pub fn can_accrue(self) -> bool {
        matches!(self, Self::Study)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Study => "study",
            Self::Rest => "rest",
            Self::Dnd => "dnd",
            Self::Paused => "paused",
            Self::Unavailable => "unavailable",
        }
    }
}

/// Why the classifier produced the scene it did.
///
/// Carried on every verdict so a test — and the eventual status panel — can say
/// *why* the companion is quiet, instead of showing a bare label.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneReason {
    /// No study application in front, and nothing else to report.
    NoQualifyingWindow,
    /// The debounce window elapsed and the app is now stable.
    StableStudyApp,
    /// A different whitelisted app took over; the round continues.
    StudyAppSwitched,
    /// Our own window holds focus, still inside the 30 s context tolerance.
    SelfWindowRetained,
    /// Our own window held focus past the tolerance; context dropped.
    SelfWindowExpired,
    /// Input idle crossed the rest threshold.
    IdleThreshold,
    /// A window covers its monitor.
    Fullscreen,
    /// Fullscreen ended, but not enough quiet samples have arrived yet.
    FullscreenSettling,
    /// Session locked, suspended or disconnected.
    SessionInactive,
    /// Foreground, idle or geometry could not be read.
    SensorUnavailable,
    /// The sample arrived before a required fresh reading, or the gap was too
    /// long to trust.
    StaleSample,
}

/// One classified instant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneVerdict {
    pub scene: Scene,
    pub reason: SceneReason,
    /// The study application the current context belongs to, if any.
    ///
    /// Survives a visit to our own window and to other applications, so the
    /// timing layer can continue the same round instead of starting a new one.
    pub study_app: Option<StudyApp>,
    /// Whether this specific sample may credit study time.
    pub study_allowed: bool,
    /// Milliseconds since the previous sample.
    pub gap_ms: u64,
    /// False when the gap is too long (a suspension, a stalled sampler) or the
    /// clock went backwards. An untrusted gap yields zero credit.
    pub gap_trusted: bool,
    /// True while a study application is confirmed rather than still settling.
    pub stable: bool,
    pub at_ms: u64,
    /// Our own window state, for diagnostics and for the greeting rules.
    pub self_window: SelfWindowState,
}

impl SceneVerdict {
    /// Milliseconds this sample may add to a study round.
    ///
    /// **This is the only time quantity this layer decides.** It reports the
    /// interval that just elapsed, and only when the interval is both trusted
    /// and allowed to count. Accumulating it is the timing layer's job.
    ///
    /// The debounce period is never credited because every sample inside it
    /// carries `study_allowed = false`.
    pub fn accruable_ms(&self) -> u64 {
        if self.study_allowed && self.gap_trusted {
            self.gap_ms
        } else {
            0
        }
    }
}

/// Tunables for classification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneConfig {
    /// How long a study application must hold the foreground before it counts.
    pub study_stable_seconds: u64,
    /// How long our own window may hold the study context.
    pub self_window_grace_seconds: u64,
    /// Input idle time that means the user has left.
    pub idle_rest_seconds: u64,
    /// Consecutive quiet samples required to leave do-not-disturb.
    pub dnd_exit_samples: u32,
    /// Longest sample gap that may still be credited.
    ///
    /// A gap longer than this means the sampler was not running — suspended,
    /// starved, or restarted — and the missing time is unobserved, so it cannot
    /// be credited. Six seconds is six times the one-second sampling period.
    pub max_sample_gap_seconds: u64,
}

impl Default for SceneConfig {
    fn default() -> Self {
        Self {
            study_stable_seconds: 10,
            self_window_grace_seconds: 30,
            idle_rest_seconds: 300,
            dnd_exit_samples: 2,
            max_sample_gap_seconds: 6,
        }
    }
}

impl SceneConfig {
    pub fn study_stable_ms(&self) -> u64 {
        self.study_stable_seconds.saturating_mul(1_000)
    }

    pub fn idle_rest_ms(&self) -> u64 {
        self.idle_rest_seconds.saturating_mul(1_000)
    }

    pub fn max_sample_gap_ms(&self) -> u64 {
        self.max_sample_gap_seconds.saturating_mul(1_000)
    }

    /// The [`ContextConfig`] view of the same tunables, so the self-window and
    /// greeting rules keep reading one source of truth.
    pub fn context_config(&self) -> ContextConfig {
        ContextConfig {
            self_window_grace_seconds: self.self_window_grace_seconds,
            ..ContextConfig::default()
        }
    }
}

/// Session events that arrive from the Windows lifecycle thread.
///
/// Kept platform-neutral here so the classifier can be tested on any host.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionEvent {
    Lock,
    Unlock,
    Suspend,
    Resume,
    Disconnect,
    Connect,
}

impl SessionEvent {
    /// Whether this event means "stop everything now".
    pub fn pauses(self) -> bool {
        matches!(self, Self::Lock | Self::Suspend | Self::Disconnect)
    }

    /// Whether this event requires a fresh reading before the scene may be
    /// restored. True for both directions: the sample in flight when the event
    /// happened describes a world that no longer exists.
    pub fn requires_fresh_sample(self) -> bool {
        true
    }

    pub fn session_state(self) -> Option<SessionState> {
        match self {
            Self::Lock => Some(SessionState::Locked),
            // A disconnected console session is not the same OS state as a
            // suspend, but for this layer both mean "nobody is here", and
            // conflating them is safer than inventing a third pause reason.
            Self::Disconnect => Some(SessionState::Suspended),
            Self::Suspend => Some(SessionState::Suspended),
            Self::Unlock | Self::Resume | Self::Connect => Some(SessionState::Active),
        }
    }
}

/// Classifies a sample stream into scenes.
#[derive(Clone, Debug)]
pub struct SceneClassifier {
    config: SceneConfig,
    grace: SelfWindowGrace,
    /// The app being timed towards stability, and when it appeared.
    candidate: Option<(StudyApp, u64)>,
    /// The app the current context belongs to.
    study_app: Option<StudyApp>,
    /// True while a study application is confirmed, not still settling.
    stable: bool,
    /// Fullscreen is currently suppressing reminders.
    dnd: bool,
    /// Consecutive samples without fullscreen, counted while in DND.
    dnd_quiet: u32,
    /// Session state asserted by the lifecycle thread.
    session_override: Option<SessionState>,
    /// Set by a lifecycle event: no scene may be restored from a sample taken
    /// at or before this instant.
    fresh_after_ms: Option<u64>,
    /// Previous sample timestamp, for gap accounting.
    last_at_ms: Option<u64>,
    /// Timestamp of the sample being classified right now.
    current_at_ms: u64,
    /// Last computed verdict, so a caller can read the state without sampling.
    last: Option<SceneVerdict>,
}

impl SceneClassifier {
    pub fn new(config: SceneConfig) -> Self {
        let grace = SelfWindowGrace::new(config.self_window_grace_seconds);
        Self {
            config,
            grace,
            candidate: None,
            study_app: None,
            stable: false,
            dnd: false,
            dnd_quiet: 0,
            session_override: None,
            fresh_after_ms: None,
            last_at_ms: None,
            current_at_ms: 0,
            last: None,
        }
    }

    pub fn config(&self) -> SceneConfig {
        self.config
    }

    pub fn last_verdict(&self) -> Option<&SceneVerdict> {
        self.last.as_ref()
    }

    /// Whether do-not-disturb is currently held.
    pub fn in_dnd(&self) -> bool {
        self.dnd
    }

    /// The study application the current context belongs to.
    pub fn study_app(&self) -> Option<StudyApp> {
        self.study_app
    }

    pub fn is_stable(&self) -> bool {
        self.stable
    }

    /// Feed a lifecycle event.
    ///
    /// Called from the service thread when the lifecycle thread reports one. A
    /// pausing event drops every streak immediately: the debounce, the DND quiet
    /// count and the self-window grace all describe conditions that no longer
    /// hold. It also records the instant, and the next sample must be newer than
    /// it — a sample already in flight when the screen locked says nothing about
    /// what happens after the unlock.
    pub fn on_session_event(&mut self, event: SessionEvent, at_ms: u64) {
        if let Some(state) = event.session_state() {
            self.session_override = Some(state);
        }
        if event.pauses() {
            self.reset_tracking();
        }
        self.fresh_after_ms = Some(at_ms);
    }

    /// Forget every streak but keep the study application, which is what makes
    /// "continue the same round after a short interruption" possible.
    fn reset_tracking(&mut self) {
        self.candidate = None;
        self.stable = false;
        self.dnd_quiet = 0;
        self.grace.reset();
    }

    /// Classify one sample.
    pub fn observe(&mut self, sample: &ContextSample) -> SceneVerdict {
        // Gap accounting first: everything below may consult it.
        let gap_ms = match self.last_at_ms {
            Some(previous) => gap_between(previous, sample.at_ms),
            None => 0,
        };
        let gap_trusted = self.gap_is_trusted(gap_ms);
        self.current_at_ms = sample.at_ms;

        // A sample taken at or before the last lifecycle event is stale by
        // definition: it describes the world before the lock or resume.
        let stale = matches!(self.fresh_after_ms, Some(limit) if sample.at_ms <= limit);

        let self_window = self.grace.observe(sample);
        let session = self.session_override.unwrap_or(sample.session);

        let verdict = if stale {
            SceneVerdict {
                scene: Scene::Unavailable,
                reason: SceneReason::StaleSample,
                study_app: self.study_app,
                study_allowed: false,
                gap_ms,
                gap_trusted,
                stable: false,
                at_ms: sample.at_ms,
                self_window,
            }
        } else if session != SessionState::Active {
            // Locked, suspended, disconnected or unknown session. Highest
            // priority: no foreground reading can override this.
            self.reset_tracking();
            SceneVerdict {
                scene: if session == SessionState::Unknown {
                    Scene::Unavailable
                } else {
                    Scene::Paused
                },
                reason: if session == SessionState::Unknown {
                    SceneReason::SensorUnavailable
                } else {
                    SceneReason::SessionInactive
                },
                study_app: self.study_app,
                study_allowed: false,
                gap_ms,
                gap_trusted,
                stable: false,
                at_ms: sample.at_ms,
                self_window,
            }
        } else {
            self.classify_active(sample, gap_ms, gap_trusted, self_window)
        };

        // The fresh-sample requirement is satisfied only by a newer sample that
        // was not itself rejected for being stale.
        if !stale {
            self.fresh_after_ms = None;
        }
        self.last_at_ms = Some(sample.at_ms);
        self.last = Some(verdict.clone());
        verdict
    }

    fn gap_is_trusted(&self, gap_ms: u64) -> bool {
        gap_ms <= self.config.max_sample_gap_ms()
    }

    /// The normal path: session is active and the sample is fresh.
    fn classify_active(
        &mut self,
        sample: &ContextSample,
        gap_ms: u64,
        gap_trusted: bool,
        self_window: SelfWindowState,
    ) -> SceneVerdict {
        let at_ms = sample.at_ms;

        // 1. Sensor trust. An unknown foreground, an unreadable idle counter or
        //    an untrusted gap all mean "we do not know what is happening", and
        //    guessing would be the one thing this layer must never do.
        if sample.foreground == Foreground::Unknown || !sample.idle_known {
            self.reset_tracking();
            return self.mk(
                Scene::Unavailable,
                SceneReason::SensorUnavailable,
                self.study_app,
                false,
                false,
                gap_ms,
                gap_trusted,
                at_ms,
                self_window,
            );
        }
        if !gap_trusted {
            self.reset_tracking();
            return self.mk(
                Scene::Unavailable,
                SceneReason::StaleSample,
                self.study_app,
                false,
                false,
                gap_ms,
                gap_trusted,
                at_ms,
                self_window,
            );
        }

        // 2. Do-not-disturb. Our own fullscreen window is not an interruption
        //    the user asked for, so it is excluded.
        let fullscreen_now = sample.fullscreen && sample.foreground != Foreground::SelfWindow;
        if fullscreen_now {
            self.dnd = true;
            self.dnd_quiet = 0;
            self.reset_tracking();
            return self.mk(
                Scene::Dnd,
                SceneReason::Fullscreen,
                self.study_app,
                false,
                false,
                gap_ms,
                gap_trusted,
                at_ms,
                self_window,
            );
        }
        if self.dnd {
            // Leaving fullscreen needs a few quiet samples, otherwise a window
            // that flickers (a video player returning from exclusive mode, a
            // game alt-tab) would clear and re-enter DND every second.
            self.dnd_quiet = self.dnd_quiet.saturating_add(1);
            if self.dnd_quiet < self.config.dnd_exit_samples {
                return self.mk(
                    Scene::Dnd,
                    SceneReason::FullscreenSettling,
                    self.study_app,
                    false,
                    false,
                    gap_ms,
                    gap_trusted,
                    at_ms,
                    self_window,
                );
            }
            self.dnd = false;
            self.dnd_quiet = 0;
            // Falls through: the scene is re-evaluated on this same sample.
        } else {
            self.dnd_quiet = 0;
        }

        // 3. Rest. Input idle is a proxy for presence, not for attention.
        if sample.idle_ms >= self.config.idle_rest_ms() {
            // Entering rest drops the streaks: coming back requires the same
            // stability as a fresh start.
            self.reset_tracking();
            return self.mk(
                Scene::Rest,
                SceneReason::IdleThreshold,
                self.study_app,
                false,
                false,
                gap_ms,
                gap_trusted,
                at_ms,
                self_window,
            );
        }

        // 4. Our own window. Holds the *context* but never credits time.
        if sample.foreground == Foreground::SelfWindow {
            return match self_window {
                SelfWindowState::WithinGrace { .. } if self.stable => {
                    // The round continues; the pet interaction does not count.
                    self.mk(
                        Scene::Study,
                        SceneReason::SelfWindowRetained,
                        self.study_app,
                        false,
                        true,
                        gap_ms,
                        gap_trusted,
                        at_ms,
                        self_window,
                    )
                }
                SelfWindowState::WithinGrace { .. } => self.mk(
                    Scene::Idle,
                    SceneReason::SelfWindowRetained,
                    self.study_app,
                    false,
                    false,
                    gap_ms,
                    gap_trusted,
                    at_ms,
                    self_window,
                ),
                _ => {
                    // Past the tolerance the context is dropped, so the next
                    // study app has to earn its ten seconds again.
                    self.reset_tracking();
                    self.mk(
                        Scene::Idle,
                        SceneReason::SelfWindowExpired,
                        self.study_app,
                        false,
                        false,
                        gap_ms,
                        gap_trusted,
                        at_ms,
                        self_window,
                    )
                }
            };
        }

        // 5. The study application itself.
        if let Some(app) = sample.foreground.study_app() {
            return self.observe_study_app(app, gap_ms, gap_trusted, self_window);
        }

        // 6. Anything else: auto-study loses its qualification immediately, with
        //    no debounce and no hold. The accumulated round is untouched — the
        //    `study_app` context survives — but this sample credits nothing.
        self.reset_tracking();
        self.mk(
            Scene::Idle,
            SceneReason::NoQualifyingWindow,
            self.study_app,
            false,
            false,
            gap_ms,
            gap_trusted,
            at_ms,
            self_window,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn mk(
        &self,
        scene: Scene,
        reason: SceneReason,
        study_app: Option<StudyApp>,
        study_allowed: bool,
        stable: bool,
        gap_ms: u64,
        gap_trusted: bool,
        at_ms: u64,
        self_window: SelfWindowState,
    ) -> SceneVerdict {
        SceneVerdict {
            scene,
            reason,
            study_app,
            study_allowed,
            gap_ms,
            gap_trusted,
            stable,
            at_ms,
            self_window,
        }
    }

    fn observe_study_app(
        &mut self,
        app: StudyApp,
        gap_ms: u64,
        gap_trusted: bool,
        self_window: SelfWindowState,
    ) -> SceneVerdict {
        if self.stable {
            if self.study_app == Some(app) {
                return self.mk(
                    Scene::Study,
                    SceneReason::StableStudyApp,
                    self.study_app,
                    true,
                    true,
                    gap_ms,
                    gap_trusted,
                    self.at_ms_for_verdict(),
                    self_window,
                );
            }
            // A different whitelisted app. The round continues without a new
            // debounce, but the switching interval itself is discounted: the
            // sample straddles two applications, so crediting it would be a
            // guess.
            self.study_app = Some(app);
            return self.mk(
                Scene::Study,
                SceneReason::StudyAppSwitched,
                Some(app),
                false,
                true,
                gap_ms,
                gap_trusted,
                self.at_ms_for_verdict(),
                self_window,
            );
        }

        // Not confirmed yet: run the debounce.
        let candidate_since = match self.candidate {
            Some((candidate, since)) if candidate == app => Some(since),
            _ => None,
        };
        match candidate_since {
            Some(since) => {
                let now = self.at_ms_for_verdict();
                if now.saturating_sub(since) >= self.config.study_stable_ms() {
                    self.stable = true;
                    self.study_app = Some(app);
                    self.mk(
                        Scene::Study,
                        SceneReason::StableStudyApp,
                        Some(app),
                        true,
                        true,
                        gap_ms,
                        gap_trusted,
                        now,
                        self_window,
                    )
                } else {
                    self.mk(
                        Scene::Idle,
                        SceneReason::NoQualifyingWindow,
                        self.study_app.or(Some(app)),
                        false,
                        false,
                        gap_ms,
                        gap_trusted,
                        now,
                        self_window,
                    )
                }
            }
            None => {
                // First sighting, or a different app than the one being timed.
                // Either way the clock restarts; a switch during the debounce is
                // not a stable streak.
                let now = self.at_ms_for_verdict();
                self.candidate = Some((app, now));
                self.mk(
                    Scene::Idle,
                    SceneReason::NoQualifyingWindow,
                    self.study_app.or(Some(app)),
                    false,
                    false,
                    gap_ms,
                    gap_trusted,
                    now,
                    self_window,
                )
            }
        }
    }

    /// Timestamp of the sample currently being classified.
    ///
    /// `observe` records the previous sample in `last_at_ms`; the current one is
    /// stored in `current_at_ms` for the duration of classification so the
    /// helpers do not need it threaded through six call sites.
    fn at_ms_for_verdict(&self) -> u64 {
        self.current_at_ms
    }
}

/// Milliseconds from `previous` to `now`, tolerating a clock that went backwards.
///
/// A backwards jump yields zero rather than a wrapped-around huge value. Both a
/// huge credit and a negative one are worse than losing one interval.
fn gap_between(previous: u64, now: u64) -> u64 {
    now.saturating_sub(previous)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{Clock, MockClock};

    /// Drives a classifier over a scripted timeline, one sample per second
    /// unless told otherwise.
    struct Timeline {
        clock: MockClock,
        classifier: SceneClassifier,
        verdicts: Vec<SceneVerdict>,
    }

    impl Timeline {
        fn new(config: SceneConfig) -> Self {
            Self {
                clock: MockClock::at_midnight("2026-12-06"),
                classifier: SceneClassifier::new(config),
                verdicts: Vec::new(),
            }
        }

        fn sample(&self, foreground: Foreground) -> ContextSample {
            ContextSample::on(&self.clock, foreground)
        }

        fn observe(&mut self, sample: ContextSample) -> SceneVerdict {
            let verdict = self.classifier.observe(&sample);
            self.verdicts.push(verdict.clone());
            verdict
        }

        /// Study app for `seconds`, sampling once per second.
        fn study_for(&mut self, app: StudyApp, seconds: u64) -> SceneVerdict {
            let mut last = self.observe(ContextSample::studying(&self.clock, app));
            for _ in 1..seconds {
                self.clock.advance(1_000);
                last = self.observe(ContextSample::studying(&self.clock, app));
            }
            last
        }

        fn other_for(&mut self, foreground: Foreground, seconds: u64) -> SceneVerdict {
            let mut last = self.observe(self.sample(foreground));
            for _ in 1..seconds {
                self.clock.advance(1_000);
                last = self.observe(self.sample(foreground));
            }
            last
        }

        fn advance(&mut self, ms: u64) {
            self.clock.advance(ms);
        }

        fn total_accruable(&self) -> u64 {
            self.verdicts.iter().map(|v| v.accruable_ms()).sum()
        }
    }

    // ---- debounce ------------------------------------------------------

    #[test]
    fn eight_seconds_of_study_is_not_yet_study() {
        let mut t = Timeline::new(SceneConfig::default());
        // Samples at 0,1,...,8 s: the app has held the foreground for eight full
        // seconds, two short of the threshold.
        let last = t.study_for(StudyApp::VsCode, 9);
        assert_eq!(last.at_ms, 8_000);
        assert_eq!(last.scene, Scene::Idle, "{last:?}");
        assert!(!last.stable);
        assert_eq!(last.accruable_ms(), 0);
        assert_eq!(t.total_accruable(), 0, "the debounce must credit nothing");
    }

    #[test]
    fn ten_seconds_of_study_enters_study() {
        let mut t = Timeline::new(SceneConfig::default());
        let last = t.study_for(StudyApp::VsCode, 11); // t=0..10s inclusive
        assert_eq!(last.scene, Scene::Study, "{last:?}");
        assert_eq!(last.reason, SceneReason::StableStudyApp);
        assert!(last.stable && last.study_allowed);
        // Ten seconds of debounce are uncredited; only the final interval counts.
        assert_eq!(t.total_accruable(), 1_000);
    }

    #[test]
    fn study_app_switch_during_debounce_restarts_the_clock() {
        let mut t = Timeline::new(SceneConfig::default());
        t.study_for(StudyApp::VsCode, 6); // 5s elapsed
        t.advance(1_000);
        // CLion appears: the streak was never stable, so it cannot inherit it.
        t.observe(ContextSample::studying(&t.clock, StudyApp::Clion));
        assert!(!t.classifier.is_stable());
        t.advance(1_000);
        let last = t.observe(ContextSample::studying(&t.clock, StudyApp::Clion));
        assert_eq!(last.scene, Scene::Idle, "CLion alone has not earned 10s");
    }

    // ---- whitelist switching ------------------------------------------

    #[test]
    fn switching_between_study_apps_keeps_the_scene() {
        let mut t = Timeline::new(SceneConfig::default());
        t.study_for(StudyApp::VsCode, 11); // stable at t=10s
        t.advance(1_000);
        let switched = t.observe(ContextSample::studying(&t.clock, StudyApp::Clion));
        assert_eq!(switched.scene, Scene::Study);
        assert_eq!(switched.reason, SceneReason::StudyAppSwitched);
        assert!(switched.stable, "the round must not restart");
        assert_eq!(switched.study_app, Some(StudyApp::Clion));
        // The straddling interval is discounted, one sample only.
        assert_eq!(switched.accruable_ms(), 0);
        t.advance(1_000);
        let next = t.observe(ContextSample::studying(&t.clock, StudyApp::Clion));
        assert_eq!(next.scene, Scene::Study);
        assert_eq!(next.accruable_ms(), 1_000);
    }

    // ---- leaving and returning ----------------------------------------

    #[test]
    fn other_application_stops_accrual_immediately() {
        let mut t = Timeline::new(SceneConfig::default());
        t.study_for(StudyApp::VsCode, 11);
        t.advance(1_000);
        let left = t.observe(t.sample(Foreground::Other));
        assert_eq!(left.scene, Scene::Idle);
        assert_eq!(left.reason, SceneReason::NoQualifyingWindow);
        assert!(!left.study_allowed);
        assert_eq!(left.accruable_ms(), 0, "no grace on the way out");
        // The context survives so the round can continue.
        assert_eq!(left.study_app, Some(StudyApp::VsCode));
    }

    #[test]
    fn returning_to_study_needs_the_full_debounce_again() {
        let mut t = Timeline::new(SceneConfig::default());
        t.study_for(StudyApp::VsCode, 11);
        t.other_for(Foreground::Other, 3);
        // Back on the IDE: it must earn ten seconds again.
        let mut last = t.observe(ContextSample::studying(&t.clock, StudyApp::VsCode));
        assert_eq!(last.scene, Scene::Idle);
        for _ in 1..10 {
            t.advance(1_000);
            last = t.observe(ContextSample::studying(&t.clock, StudyApp::VsCode));
        }
        assert_eq!(last.scene, Scene::Idle, "9s is not enough");
        t.advance(1_000);
        last = t.observe(ContextSample::studying(&t.clock, StudyApp::VsCode));
        assert_eq!(last.scene, Scene::Study, "10s is enough");
    }

    // ---- self window ---------------------------------------------------

    #[test]
    fn self_window_retains_context_but_credits_nothing() {
        let mut t = Timeline::new(SceneConfig::default());
        t.study_for(StudyApp::VsCode, 11);
        t.advance(1_000);
        let touching = t.observe(t.sample(Foreground::SelfWindow));
        assert_eq!(touching.scene, Scene::Study, "context is retained");
        assert_eq!(touching.reason, SceneReason::SelfWindowRetained);
        assert!(!touching.study_allowed, "pet interaction is not study");
        assert_eq!(touching.accruable_ms(), 0);
    }

    #[test]
    fn self_window_context_expires_after_thirty_seconds() {
        let mut t = Timeline::new(SceneConfig::default());
        t.study_for(StudyApp::VsCode, 11);
        // 30 s of our own window: still retained at exactly 30 s.
        let at_thirty = t.other_for(Foreground::SelfWindow, 31); // t .. +30s
        assert_eq!(at_thirty.scene, Scene::Study, "{at_thirty:?}");
        assert_eq!(at_thirty.self_window, SelfWindowState::WithinGrace { held_ms: 30_000 });
        // One more second tips it over.
        t.advance(1_000);
        let expired = t.observe(t.sample(Foreground::SelfWindow));
        assert_eq!(expired.scene, Scene::Idle);
        assert_eq!(expired.reason, SceneReason::SelfWindowExpired);
        assert!(!expired.stable);
    }

    #[test]
    fn returning_from_self_window_inside_grace_resumes_without_debounce() {
        let mut t = Timeline::new(SceneConfig::default());
        t.study_for(StudyApp::VsCode, 11);
        t.other_for(Foreground::SelfWindow, 5);
        t.advance(1_000);
        let back = t.observe(ContextSample::studying(&t.clock, StudyApp::VsCode));
        assert_eq!(back.scene, Scene::Study, "no new ten seconds needed");
        assert!(back.study_allowed);
    }

    // ---- idle ----------------------------------------------------------

    #[test]
    fn idle_299_is_not_rest_and_300_is() {
        let mut t = Timeline::new(SceneConfig::default());
        t.study_for(StudyApp::VsCode, 11);
        t.advance(1_000);
        let almost = t.observe(ContextSample::studying(&t.clock, StudyApp::VsCode).with_idle_ms(299_000));
        assert_eq!(almost.scene, Scene::Study, "299 s is still study");
        t.advance(1_000);
        let rest = t.observe(ContextSample::studying(&t.clock, StudyApp::VsCode).with_idle_ms(300_000));
        assert_eq!(rest.scene, Scene::Rest);
        assert_eq!(rest.reason, SceneReason::IdleThreshold);
        assert_eq!(rest.accruable_ms(), 0, "rest credits nothing");
    }

    #[test]
    fn unknown_idle_is_not_activity() {
        let mut t = Timeline::new(SceneConfig::default());
        t.study_for(StudyApp::VsCode, 11);
        t.advance(1_000);
        let blind = t.observe(
            ContextSample::studying(&t.clock, StudyApp::VsCode).with_idle_unknown(0),
        );
        assert_eq!(blind.scene, Scene::Unavailable);
        assert_eq!(blind.accruable_ms(), 0);
    }

    // ---- fullscreen ----------------------------------------------------

    #[test]
    fn fullscreen_enters_dnd_immediately() {
        let mut t = Timeline::new(SceneConfig::default());
        t.study_for(StudyApp::VsCode, 11);
        t.advance(1_000);
        let dnd = t.observe(
            ContextSample::studying(&t.clock, StudyApp::VsCode).with_fullscreen(true),
        );
        assert_eq!(dnd.scene, Scene::Dnd);
        assert_eq!(dnd.reason, SceneReason::Fullscreen);
        assert_eq!(dnd.accruable_ms(), 0);
        assert!(t.classifier.in_dnd());
    }

    #[test]
    fn leaving_fullscreen_needs_two_quiet_samples() {
        let mut t = Timeline::new(SceneConfig::default());
        t.study_for(StudyApp::VsCode, 11);
        t.advance(1_000);
        t.observe(ContextSample::studying(&t.clock, StudyApp::VsCode).with_fullscreen(true));
        // First quiet sample: still DND.
        t.advance(1_000);
        let first = t.observe(ContextSample::studying(&t.clock, StudyApp::VsCode));
        assert_eq!(first.scene, Scene::Dnd);
        assert_eq!(first.reason, SceneReason::FullscreenSettling);
        // Second quiet sample: released, and the scene is evaluated again.
        t.advance(1_000);
        let second = t.observe(ContextSample::studying(&t.clock, StudyApp::VsCode));
        assert_ne!(second.scene, Scene::Dnd);
        assert!(!t.classifier.in_dnd());
    }

    #[test]
    fn own_fullscreen_window_does_not_trigger_dnd() {
        let mut t = Timeline::new(SceneConfig::default());
        t.observe(t.sample(Foreground::SelfWindow).with_fullscreen(true));
        assert!(!t.classifier.in_dnd());
    }

    // ---- session -------------------------------------------------------

    #[test]
    fn lock_pauses_at_once_and_resume_needs_a_fresh_sample() {
        let mut t = Timeline::new(SceneConfig::default());
        t.study_for(StudyApp::VsCode, 11);
        let locked_at = t.clock.monotonic_ms(); // 10_000
        t.classifier.on_session_event(SessionEvent::Lock, locked_at);
        t.advance(1_000);
        let paused = t.observe(ContextSample::studying(&t.clock, StudyApp::VsCode));
        assert_eq!(paused.scene, Scene::Paused);
        assert_eq!(paused.reason, SceneReason::SessionInactive);
        assert_eq!(paused.accruable_ms(), 0);

        // Ten minutes later the user unlocks. Nothing sampled during that time
        // may be restored.
        let unlocked_at = locked_at + 600_000;
        t.classifier.on_session_event(SessionEvent::Unlock, unlocked_at);
        let stale = t.observe(ContextSample::studying(&t.clock, StudyApp::VsCode));
        assert_eq!(stale.scene, Scene::Unavailable);
        assert_eq!(stale.reason, SceneReason::StaleSample, "t=11s is before the unlock");

        // The first sample after the unlock is fresh, but its gap spans the whole
        // lock, so the interval is unobserved and credits nothing.
        t.advance(600_000);
        let across_lock = t.observe(ContextSample::studying(&t.clock, StudyApp::VsCode));
        assert_eq!(across_lock.scene, Scene::Unavailable);
        assert!(!across_lock.gap_trusted);
        assert_eq!(across_lock.accruable_ms(), 0, "a 10-minute lock credits nothing");

        // From here the sample cadence is normal again, and stability rebuilds
        // from zero rather than resuming.
        t.advance(1_000);
        let fresh = t.observe(ContextSample::studying(&t.clock, StudyApp::VsCode));
        assert_eq!(fresh.scene, Scene::Idle, "stability starts over");
        assert!(!fresh.stable);
        assert!(fresh.gap_trusted);
    }

    #[test]
    fn suspend_and_disconnect_both_pause() {
        for event in [SessionEvent::Suspend, SessionEvent::Disconnect] {
            let mut t = Timeline::new(SceneConfig::default());
            t.study_for(StudyApp::VsCode, 11);
            t.classifier.on_session_event(event, t.clock.monotonic_ms());
            t.advance(1_000);
            let verdict = t.observe(ContextSample::studying(&t.clock, StudyApp::VsCode));
            assert_eq!(verdict.scene, Scene::Paused, "{event:?}");
        }
    }

    // ---- anomalous samples ---------------------------------------------

    #[test]
    fn long_gap_never_backfills() {
        let mut t = Timeline::new(SceneConfig::default());
        t.study_for(StudyApp::VsCode, 11);
        // The sampler was not running for an hour: the interval is unobserved.
        t.advance(3_600_000);
        let after = t.observe(ContextSample::studying(&t.clock, StudyApp::VsCode));
        assert_eq!(after.scene, Scene::Unavailable);
        assert_eq!(after.reason, SceneReason::StaleSample);
        assert!(!after.gap_trusted);
        assert_eq!(after.accruable_ms(), 0);
    }

    #[test]
    fn a_six_second_gap_is_still_trusted() {
        let mut t = Timeline::new(SceneConfig::default());
        t.study_for(StudyApp::VsCode, 11);
        t.advance(6_000);
        let verdict = t.observe(ContextSample::studying(&t.clock, StudyApp::VsCode));
        assert!(verdict.gap_trusted);
        assert_eq!(verdict.accruable_ms(), 6_000);
    }

    #[test]
    fn unknown_foreground_is_unavailable_and_credits_nothing() {
        let mut t = Timeline::new(SceneConfig::default());
        t.study_for(StudyApp::VsCode, 11);
        t.advance(1_000);
        let verdict = t.observe(t.sample(Foreground::Unknown));
        assert_eq!(verdict.scene, Scene::Unavailable);
        assert_eq!(verdict.accruable_ms(), 0);
    }

    #[test]
    fn clock_going_backwards_credits_zero_rather_than_a_huge_gap() {
        let mut t = Timeline::new(SceneConfig::default());
        t.study_for(StudyApp::VsCode, 11);
        // A sample whose timestamp is earlier than the previous one.
        let mut sample = ContextSample::studying(&t.clock, StudyApp::VsCode);
        sample.at_ms = sample.at_ms.saturating_sub(5_000);
        let verdict = t.classifier.observe(&sample);
        assert_eq!(verdict.gap_ms, 0);
        assert_eq!(verdict.accruable_ms(), 0);
    }

    #[test]
    #[cfg(windows)]
    fn idle_tick_wrap_is_handled() {
        use crate::context::windows_source::idle_from_ticks;
        // Just before the 49.7-day wrap: 5 s of idle.
        let now = 1_000u32; // wrapped past 0
        let last_input = u32::MAX - 4_000;
        assert_eq!(idle_from_ticks(now, last_input), 4_000 + 1_000 + 1);
    }

    // ---- priority ------------------------------------------------------

    #[test]
    fn lock_outranks_fullscreen() {
        let mut t = Timeline::new(SceneConfig::default());
        t.classifier.on_session_event(SessionEvent::Lock, 0);
        t.advance(1_000);
        // A fullscreen window is in front, but a locked session cannot be
        // doing anything with it.
        let verdict = t.observe(
            ContextSample::studying(&t.clock, StudyApp::VsCode).with_fullscreen(true),
        );
        assert_eq!(verdict.scene, Scene::Paused);
    }

    #[test]
    fn dnd_outranks_rest_and_study() {
        let mut t = Timeline::new(SceneConfig::default());
        t.study_for(StudyApp::VsCode, 11);
        t.advance(1_000);
        let verdict = t.observe(
            ContextSample::studying(&t.clock, StudyApp::VsCode)
                .with_fullscreen(true)
                .with_idle_ms(400_000),
        );
        assert_eq!(verdict.scene, Scene::Dnd);
    }

    #[test]
    fn rest_outranks_study() {
        let mut t = Timeline::new(SceneConfig::default());
        t.study_for(StudyApp::VsCode, 11);
        t.advance(1_000);
        let verdict = t.observe(ContextSample::studying(&t.clock, StudyApp::VsCode).with_idle_ms(300_000));
        assert_eq!(verdict.scene, Scene::Rest);
    }

    #[test]
    fn default_config_matches_the_product_defaults() {
        let config = SceneConfig::default();
        assert_eq!(config.study_stable_seconds, 10);
        assert_eq!(config.self_window_grace_seconds, 30);
        assert_eq!(config.idle_rest_seconds, 300);
        assert_eq!(config.dnd_exit_samples, 2);
        assert_eq!(config.max_sample_gap_seconds, 6);
    }
}
