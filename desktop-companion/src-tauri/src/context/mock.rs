//! Scripted context source.
//!
//! Exists so the rules above the sensor — focus streaks, break nudges, greeting
//! cooldowns — can be exercised on a virtual timeline instead of by sitting in
//! front of the real desktop for forty-five minutes.

use std::collections::VecDeque;

use super::{ContextSample, ContextSource, Foreground, MockClock, StudyApp};

/// Replays a fixed sequence of samples.
pub struct MockContextSource {
    queued: VecDeque<ContextSample>,
    last: Option<ContextSample>,
}

impl MockContextSource {
    pub fn new(samples: impl IntoIterator<Item = ContextSample>) -> Self {
        Self {
            queued: samples.into_iter().collect(),
            last: None,
        }
    }

    /// Build a sequence by advancing the mock clock between steps.
    ///
    /// Each entry is the foreground value that holds for `duration_ms`, so a
    /// script reads as a timeline: "VS Code for ten minutes, then the desktop".
    /// Takes `&MockClock` rather than `&dyn Clock` because moving time forward is
    /// not part of the [`super::Clock`] contract — the real clock must not be
    /// steerable.
    pub fn scripted(clock: &MockClock, timeline: &[(Foreground, u64)]) -> Self {
        let mut samples = Vec::new();
        for (foreground, duration_ms) in timeline {
            samples.push(ContextSample::on(clock, *foreground));
            clock.advance(*duration_ms);
        }
        Self::new(samples)
    }

    /// A study day: every app in order, five minutes apart.
    pub fn study_rotation(clock: &MockClock) -> Self {
        let mut samples = Vec::new();
        for app in StudyApp::ALL {
            samples.push(ContextSample::studying(clock, app));
            clock.advance_minutes(5);
        }
        Self::new(samples)
    }

    /// A source with nothing scripted.
    ///
    /// Used as a placeholder when a real source is moved into a sampler: it keeps
    /// the type non-optional without inventing a sample.
    pub fn empty() -> Self {
        Self::new(Vec::new())
    }

    pub fn queue_len(&self) -> usize {
        self.queued.len()
    }

    pub fn push(&mut self, sample: ContextSample) {
        self.queued.push_back(sample);
    }
}

impl ContextSource for MockContextSource {
    fn sample(&mut self) -> ContextSample {
        match self.queued.pop_front() {
            Some(sample) => {
                self.last = Some(sample.clone());
                sample
            }
            // Running dry must not panic a consumer mid-test: repeating the last
            // reading models "nothing changed", which is also what the real
            // sensor does between changes.
            None => self.last.clone().unwrap_or_else(ContextSample::empty),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_are_returned_in_order_then_the_last_one_repeats() {
        let clock = MockClock::at_midnight("2026-12-05");
        let source = MockContextSource::new(vec![
            ContextSample::studying(&clock, StudyApp::VsCode),
            ContextSample::on(&clock, Foreground::Other),
        ]);
        let mut source = source;
        assert_eq!(
            source.sample().foreground,
            Foreground::Study(StudyApp::VsCode)
        );
        assert_eq!(source.sample().foreground, Foreground::Other);
        assert_eq!(source.sample().foreground, Foreground::Other);
        assert_eq!(source.queue_len(), 0);
    }

    #[test]
    fn an_empty_mock_is_harmless() {
        let mut source = MockContextSource::new(Vec::<ContextSample>::new());
        assert_eq!(source.sample(), ContextSample::empty());
    }

    #[test]
    fn the_rotation_covers_all_five_apps() {
        let clock = MockClock::at_midnight("2026-12-05");
        let mut source = MockContextSource::study_rotation(&clock);
        let mut seen = Vec::new();
        for _ in 0..5 {
            match source.sample().foreground {
                Foreground::Study(app) => seen.push(app),
                other => panic!("expected a study app, got {other:?}"),
            }
        }
        assert_eq!(seen, StudyApp::ALL.to_vec());
    }
}
