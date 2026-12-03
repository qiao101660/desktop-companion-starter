//! Own-window handling.
//!
//! The companion watches the foreground window, which means it also sees
//! itself. Clicking the pet, dragging it, or just having it in front must not
//! read as "the user left their study application", and must not produce a
//! greeting every time.
//!
//! Two small building blocks live here:
//!
//! * [`SelfWindowGrace`] tolerates our own window holding focus for a short
//!   while before a session counts as interrupted.
//! * [`GreetingGate`] answers whether a greeting is due at a given sample.
//!
//! Neither is the Day 2 scene state machine, and neither measures study time.
//! They are pure functions of a [`ContextSample`] sequence, so the rules can be
//! pinned down now and consumed later without changing shape.

use super::{ContextSample, Foreground};

/// Tunables this layer reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContextConfig {
    /// How long our own window may hold focus before a study session is
    /// considered interrupted. Long enough to click or drag the pet, short
    /// enough that the pet cannot mask a real break.
    pub self_window_grace_seconds: u64,
    /// Minimum gap between greetings, so returning to a window repeatedly does
    /// not spam the user.
    pub greeting_cooldown_seconds: u64,
}

impl Default for ContextConfig {
    fn default() -> Self {
        Self {
            self_window_grace_seconds: 30,
            greeting_cooldown_seconds: 120,
        }
    }
}

impl ContextConfig {
    pub fn self_window_grace_ms(&self) -> u64 {
        self.self_window_grace_seconds.saturating_mul(1_000)
    }

    pub fn greeting_cooldown_ms(&self) -> u64 {
        self.greeting_cooldown_seconds.saturating_mul(1_000)
    }
}

/// What our own window is doing at one sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelfWindowState {
    /// The sample is not about our own window.
    NotSelf,
    /// Our window holds focus and is still inside the tolerance. The study
    /// session must keep running.
    WithinGrace { held_ms: u64 },
    /// Our window has held focus past the tolerance. The session should pause —
    /// but the classification stays [`Foreground::SelfWindow`]; tolerance
    /// expiring never reclassifies the window as `Other`.
    BeyondGrace { held_ms: u64 },
}

impl SelfWindowState {
    pub fn held_ms(self) -> Option<u64> {
        match self {
            Self::NotSelf => None,
            Self::WithinGrace { held_ms } | Self::BeyondGrace { held_ms } => Some(held_ms),
        }
    }

    pub fn is_self(self) -> bool {
        !matches!(self, Self::NotSelf)
    }
}

/// Tracks how long our own window has continuously held focus.
#[derive(Clone, Debug)]
pub struct SelfWindowGrace {
    grace_ms: u64,
    /// Start of the current uninterrupted self-window stretch.
    started_at_ms: Option<u64>,
    last_held_ms: u64,
}

impl SelfWindowGrace {
    pub fn new(grace_seconds: u64) -> Self {
        Self {
            grace_ms: grace_seconds.saturating_mul(1_000),
            started_at_ms: None,
            last_held_ms: 0,
        }
    }

    pub fn from_config(config: ContextConfig) -> Self {
        Self::new(config.self_window_grace_seconds)
    }

    pub fn grace_ms(&self) -> u64 {
        self.grace_ms
    }

    /// Feed one sample and get the state for it.
    ///
    /// Any sample that is not our own window ends the stretch, so a single
    /// glance at another application restarts the tolerance. That is deliberate:
    /// the grace exists for brief interactions with the pet, not as a budget that
    /// accumulates across the day.
    pub fn observe(&mut self, sample: &ContextSample) -> SelfWindowState {
        if sample.foreground != Foreground::SelfWindow {
            self.started_at_ms = None;
            self.last_held_ms = 0;
            return SelfWindowState::NotSelf;
        }

        let started = *self.started_at_ms.get_or_insert(sample.at_ms);
        // Saturating: a clock that jumps backwards must not underflow into a
        // huge "held" value and instantly expire the tolerance.
        let held_ms = sample.at_ms.saturating_sub(started);
        self.last_held_ms = held_ms;

        if held_ms > self.grace_ms {
            SelfWindowState::BeyondGrace { held_ms }
        } else {
            SelfWindowState::WithinGrace { held_ms }
        }
    }

    /// How long our own window has been in front in the current stretch.
    pub fn held_ms(&self) -> u64 {
        self.last_held_ms
    }

    pub fn reset(&mut self) {
        self.started_at_ms = None;
        self.last_held_ms = 0;
    }
}

/// Decides whether a greeting is due.
///
/// A greeting is only ever due for a study sample: never for our own window
/// (the user is interacting with the pet already), never for an unknown or
/// unrelated window, and never twice inside the cooldown.
#[derive(Clone, Debug)]
pub struct GreetingGate {
    cooldown_ms: u64,
    last_greeted_ms: Option<u64>,
}

impl GreetingGate {
    pub fn new(cooldown_seconds: u64) -> Self {
        Self {
            cooldown_ms: cooldown_seconds.saturating_mul(1_000),
            last_greeted_ms: None,
        }
    }

    pub fn from_config(config: ContextConfig) -> Self {
        Self::new(config.greeting_cooldown_seconds)
    }

    /// True when this sample should produce a greeting. Has the side effect of
    /// recording the greeting, so calling it twice for the same instant yields
    /// one greeting.
    pub fn allows(&mut self, sample: &ContextSample) -> bool {
        if !sample.foreground.is_study() {
            return false;
        }
        if let Some(last) = self.last_greeted_ms {
            if sample.at_ms.saturating_sub(last) < self.cooldown_ms {
                return false;
            }
        }
        self.last_greeted_ms = Some(sample.at_ms);
        true
    }

    /// Same question without consuming the cooldown.
    pub fn is_due(&self, sample: &ContextSample) -> bool {
        if !sample.foreground.is_study() {
            return false;
        }
        match self.last_greeted_ms {
            Some(last) => sample.at_ms.saturating_sub(last) >= self.cooldown_ms,
            None => true,
        }
    }

    pub fn last_greeted_ms(&self) -> Option<u64> {
        self.last_greeted_ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{Clock, MockClock, StudyApp};

    fn self_sample(clock: &MockClock) -> ContextSample {
        ContextSample::on(clock, Foreground::SelfWindow)
    }

    #[test]
    fn defaults_match_the_agreed_policy() {
        let config = ContextConfig::default();
        assert_eq!(config.self_window_grace_seconds, 30);
        assert_eq!(config.self_window_grace_ms(), 30_000);
        assert_eq!(config.greeting_cooldown_ms(), 120_000);
    }

    #[test]
    fn nothing_happens_while_another_window_is_in_front() {
        let clock = MockClock::at_midnight("2026-12-05");
        let mut grace = SelfWindowGrace::from_config(ContextConfig::default());
        let sample = ContextSample::studying(&clock, StudyApp::VsCode);
        assert_eq!(grace.observe(&sample), SelfWindowState::NotSelf);
        assert!(!grace.observe(&sample).is_self());
    }

    #[test]
    fn focus_is_tolerated_inside_the_grace_and_expires_after_it() {
        let clock = MockClock::at_midnight("2026-12-05");
        let mut grace = SelfWindowGrace::from_config(ContextConfig::default());

        let start = self_sample(&clock);
        assert_eq!(
            grace.observe(&start),
            SelfWindowState::WithinGrace { held_ms: 0 }
        );

        // 29 s later: still tolerated, session keeps running.
        clock.advance(29_000);
        assert_eq!(
            grace.observe(&self_sample(&clock)),
            SelfWindowState::WithinGrace { held_ms: 29_000 }
        );

        // Exactly at the boundary is still inside: the rule is "more than".
        clock.advance(1_000);
        assert_eq!(
            grace.observe(&self_sample(&clock)),
            SelfWindowState::WithinGrace { held_ms: 30_000 }
        );

        // One millisecond past it, the tolerance is up.
        clock.advance(1);
        assert_eq!(
            grace.observe(&self_sample(&clock)),
            SelfWindowState::BeyondGrace { held_ms: 30_001 }
        );
    }

    #[test]
    fn expiring_the_tolerance_does_not_reclassify_the_window() {
        let clock = MockClock::at_midnight("2026-12-05");
        let mut grace = SelfWindowGrace::from_config(ContextConfig::default());
        let mut sample = self_sample(&clock);
        grace.observe(&sample);
        clock.advance(60_000);
        sample.at_ms = clock.monotonic_ms();

        let state = grace.observe(&sample);
        assert!(matches!(state, SelfWindowState::BeyondGrace { .. }));
        // The scene may pause, but the *classification* is unchanged: this is
        // still our own window, not "some other application".
        assert_eq!(sample.foreground, Foreground::SelfWindow);
        assert_ne!(sample.foreground, Foreground::Other);
    }

    #[test]
    fn switching_away_restarts_the_tolerance() {
        let clock = MockClock::at_midnight("2026-12-05");
        let mut grace = SelfWindowGrace::from_config(ContextConfig::default());

        grace.observe(&self_sample(&clock));
        clock.advance(20_000);
        grace.observe(&self_sample(&clock));
        assert_eq!(grace.held_ms(), 20_000);

        // A glance at a study app ends the stretch.
        let study = ContextSample::studying(&clock, StudyApp::VsCode);
        assert_eq!(grace.observe(&study), SelfWindowState::NotSelf);
        assert_eq!(grace.held_ms(), 0);

        // Coming back starts from zero, not from the accumulated 20 s.
        clock.advance(1_000);
        assert_eq!(
            grace.observe(&self_sample(&clock)),
            SelfWindowState::WithinGrace { held_ms: 0 }
        );
    }

    #[test]
    fn a_clock_going_backwards_does_not_expire_the_tolerance() {
        let clock = MockClock::new(100_000, "2026-12-05");
        let mut grace = SelfWindowGrace::from_config(ContextConfig::default());
        grace.observe(&self_sample(&clock));

        // Simulate a sample whose timestamp is behind the stretch start.
        let mut earlier = self_sample(&clock);
        earlier.at_ms = 50_000;
        assert_eq!(
            grace.observe(&earlier),
            SelfWindowState::WithinGrace { held_ms: 0 }
        );
    }

    #[test]
    fn our_own_window_never_earns_a_greeting() {
        let clock = MockClock::at_midnight("2026-12-05");
        let mut gate = GreetingGate::from_config(ContextConfig::default());
        for _ in 0..5 {
            assert!(!gate.allows(&self_sample(&clock)));
            assert!(!gate.is_due(&self_sample(&clock)));
            clock.advance(10_000);
        }
        assert_eq!(gate.last_greeted_ms(), None);
    }

    #[test]
    fn a_study_sample_greets_once_per_cooldown() {
        let clock = MockClock::new(0, "2026-12-05");
        let mut gate = GreetingGate::from_config(ContextConfig::default());

        let first = ContextSample::studying(&clock, StudyApp::PyCharm);
        assert!(gate.allows(&first));
        assert_eq!(gate.last_greeted_ms(), Some(0));

        clock.advance(60_000);
        let second = ContextSample::studying(&clock, StudyApp::PyCharm);
        assert!(!gate.allows(&second), "inside the 120s cooldown");

        clock.advance(60_000);
        let third = ContextSample::studying(&clock, StudyApp::PyCharm);
        assert!(gate.allows(&third), "cooldown elapsed");

        assert!(!gate.allows(&third), "the same instant must not greet twice");
    }

    #[test]
    fn unrelated_windows_never_earn_a_greeting() {
        let clock = MockClock::at_midnight("2026-12-05");
        let mut gate = GreetingGate::from_config(ContextConfig::default());
        for foreground in [Foreground::Other, Foreground::Unknown] {
            assert!(!gate.allows(&ContextSample::on(&clock, foreground)));
        }
        assert_eq!(gate.last_greeted_ms(), None);
    }
}
