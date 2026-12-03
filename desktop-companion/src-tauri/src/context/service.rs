//! The sampling task's life.
//!
//! One sampler, started on demand, stopped on demand, and impossible to double.
//! Everything above this module reads [`ContextService::snapshot`]; nothing
//! above it touches a window handle or a thread.
//!
//! ## The single-task guarantee
//!
//! Three separate mechanisms, because one is not enough when the caller is a UI
//! that can fire a start twice before the first finishes:
//!
//! 1. A `running` flag taken with `compare_exchange`, so a second `start` on the
//!    same instance is a no-op rather than a second spawn.
//! 2. A process-wide live-thread counter, so a *second instance* cannot sneak a
//!    parallel sampler in either — the counter is global, the guard is local.
//! 3. A generation number, bumped on every start, that the sampler re-checks
//!    each tick. A stale thread that somehow outlives its stop sees a newer
//!    generation and exits at the next tick instead of writing over fresh state.
//!
//! The counters are public so a test can assert on `peak` after thirty start and
//! stop cycles rather than trusting the design.
//!
//! ## What it does not do
//!
//! No timing accumulators, no persistence, no reminders. The sampler reads a
//! sample, applies lifecycle events, classifies, and publishes the verdict.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::scene::{SceneClassifier, SceneConfig, SceneVerdict, SessionEvent};
use super::{ContextSample, ContextSource};

/// Samplers currently alive in this process.
static LIVE_SAMPLERS: AtomicU32 = AtomicU32::new(0);
/// High-water mark of [`LIVE_SAMPLERS`], never reset.
static PEAK_SAMPLERS: AtomicU32 = AtomicU32::new(0);
/// Samples taken since process start.
static TOTAL_SAMPLES: AtomicU64 = AtomicU64::new(0);
/// Sampler threads spawned since process start.
static TOTAL_STARTS: AtomicU64 = AtomicU64::new(0);

/// Observable counters, for tests and for the status panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ServiceStats {
    pub live_samplers: u32,
    pub peak_samplers: u32,
    pub total_samples: u64,
    pub total_starts: u64,
}

impl ServiceStats {
    pub fn read() -> Self {
        Self {
            live_samplers: LIVE_SAMPLERS.load(Ordering::SeqCst),
            peak_samplers: PEAK_SAMPLERS.load(Ordering::SeqCst),
            total_samples: TOTAL_SAMPLES.load(Ordering::SeqCst),
            total_starts: TOTAL_STARTS.load(Ordering::SeqCst),
        }
    }
}

/// Result of asking to start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartOutcome {
    /// A sampler was spawned.
    Started,
    /// One was already running; nothing was spawned.
    AlreadyRunning,
}

impl StartOutcome {
    pub fn started(self) -> bool {
        matches!(self, Self::Started)
    }
}

/// What the service publishes for its callers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceSnapshot {
    pub verdict: SceneVerdict,
    /// Number of lifecycle events applied so far.
    pub events_applied: u64,
    /// Samples taken so far.
    pub samples: u64,
}

struct Shared {
    running: AtomicBool,
    generation: AtomicU64,
    samples: AtomicU64,
    events_applied: AtomicU64,
    snapshot: Mutex<Option<ServiceSnapshot>>,
    /// Set by a lifecycle event so the sampler can apply it before the next
    /// classification. Kept here rather than in the classifier so that a stop
    /// and restart cannot lose an event that arrived in between.
    pending_events: Mutex<Vec<(SessionEvent, u64)>>,
    config: SceneConfig,
    interval: Duration,
}

impl Shared {
    fn publish(&self, snapshot: ServiceSnapshot) {
        if let Ok(mut guard) = self.snapshot.lock() {
            *guard = Some(snapshot);
        }
    }

    fn push_event(&self, event: SessionEvent, at_ms: u64) {
        if let Ok(mut guard) = self.pending_events.lock() {
            // Bounded: a pathological stream of events must not grow without
            // limit. The newest events are the ones that matter.
            if guard.len() >= 32 {
                guard.remove(0);
            }
            guard.push((event, at_ms));
        }
    }
}

/// Owns the one sampling task.
pub struct ContextService {
    shared: Arc<Shared>,
    sampler: Option<std::thread::JoinHandle<()>>,
    #[cfg(windows)]
    lifecycle: Option<super::LifecycleMonitor>,
}

impl ContextService {
    pub fn new(config: SceneConfig, interval: Duration) -> Self {
        Self {
            shared: Arc::new(Shared {
                running: AtomicBool::new(false),
                generation: AtomicU64::new(0),
                samples: AtomicU64::new(0),
                events_applied: AtomicU64::new(0),
                snapshot: Mutex::new(None),
                pending_events: Mutex::new(Vec::new()),
                config,
                interval,
            }),
            sampler: None,
            #[cfg(windows)]
            lifecycle: None,
        }
    }

    pub fn snapshot(&self) -> Option<ServiceSnapshot> {
        self.shared.snapshot.lock().ok().and_then(|g| g.clone())
    }

    pub fn is_running(&self) -> bool {
        self.shared.running.load(Ordering::SeqCst)
    }

    /// Total samples taken by this instance, for a cheap liveness check.
    pub fn sample_count(&self) -> u64 {
        self.shared.samples.load(Ordering::SeqCst)
    }

    #[cfg(windows)]
    pub fn lifecycle_health(&self) -> Option<super::LifecycleHealth> {
        self.lifecycle.as_ref().map(|m| m.health())
    }

    /// Start the Windows lifecycle watcher and the sampler.
    ///
    /// The lifecycle monitor is started first: an event that arrives between the
    /// first sample and the registration would otherwise be missed, and "the
    /// screen locked while nobody was watching" is exactly the case that must not
    /// be credited.
    #[cfg(windows)]
    pub fn start(&mut self) -> StartOutcome {
        self.start_with(Box::new(super::WindowsContextSource::with_system_clock()))
    }

    /// Start with an injected source. Used by tests and by the probe.
    pub fn start_with(&mut self, source: Box<dyn ContextSource + Send>) -> StartOutcome {
        // Guard 1: this instance already runs.
        if self
            .shared
            .running
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return StartOutcome::AlreadyRunning;
        }

        // Guard 2: another instance in this process already runs.
        let live = LIVE_SAMPLERS.fetch_add(1, Ordering::SeqCst) + 1;
        if live > 1 {
            LIVE_SAMPLERS.fetch_sub(1, Ordering::SeqCst);
            self.shared.running.store(false, Ordering::SeqCst);
            return StartOutcome::AlreadyRunning;
        }
        PEAK_SAMPLERS.fetch_max(live, Ordering::SeqCst);
        TOTAL_STARTS.fetch_add(1, Ordering::SeqCst);

        // Guard 3: hand the sampler the generation it belongs to.
        let generation = self.shared.generation.fetch_add(1, Ordering::SeqCst) + 1;

        // The lifecycle watcher starts before the first sample, so an event that
        // arrives during start-up is not lost.
        #[cfg(windows)]
        let lifecycle_events = {
            let mut monitor = super::LifecycleMonitor::start();
            let receiver = monitor.take_receiver();
            self.lifecycle = Some(monitor);
            receiver
        };

        let shared = self.shared.clone();
        let mut classifier = SceneClassifier::new(shared.config);
        let mut source = source;

        let handle = std::thread::Builder::new()
            .name("context-sampler".to_string())
            .spawn(move || {
                while shared.running.load(Ordering::SeqCst)
                    && shared.generation.load(Ordering::SeqCst) == generation
                {
                    // Session notifications come from the lifecycle thread, with
                    // the instant they were observed. Applying them with the
                    // sample's own timestamp would make the next sample look
                    // stale, which is the opposite of what is wanted.
                    #[cfg(windows)]
                    if let Some(receiver) = lifecycle_events.as_ref() {
                        for timed in receiver.try_iter() {
                            classifier.on_session_event(timed.event, timed.at_ms);
                            shared.events_applied.fetch_add(1, Ordering::SeqCst);
                        }
                    }

                    // Externally queued events (probe, future IPC command).
                    let queued: Vec<(SessionEvent, u64)> = shared
                        .pending_events
                        .lock()
                        .map(|mut guard| std::mem::take(&mut *guard))
                        .unwrap_or_default();
                    for (event, at_ms) in queued {
                        classifier.on_session_event(event, at_ms);
                        shared.events_applied.fetch_add(1, Ordering::SeqCst);
                    }

                    let sample: ContextSample = source.sample();
                    let verdict = classifier.observe(&sample);
                    TOTAL_SAMPLES.fetch_add(1, Ordering::SeqCst);
                    let samples = shared.samples.fetch_add(1, Ordering::SeqCst) + 1;
                    shared.publish(ServiceSnapshot {
                        verdict,
                        events_applied: shared.events_applied.load(Ordering::SeqCst),
                        samples,
                    });

                    // Sleep in slices so a stop does not wait a whole interval.
                    let deadline = std::time::Instant::now() + shared.interval;
                    while std::time::Instant::now() < deadline {
                        if !shared.running.load(Ordering::SeqCst) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(20).min(
                            deadline.saturating_duration_since(std::time::Instant::now()),
                        ));
                    }
                }
                LIVE_SAMPLERS.fetch_sub(1, Ordering::SeqCst);
            });

        match handle {
            Ok(handle) => {
                self.sampler = Some(handle);
                StartOutcome::Started
            }
            Err(_) => {
                // Could not spawn: undo both guards so a retry is possible.
                LIVE_SAMPLERS.fetch_sub(1, Ordering::SeqCst);
                self.shared.running.store(false, Ordering::SeqCst);
                #[cfg(windows)]
                {
                    if let Some(mut monitor) = self.lifecycle.take() {
                        monitor.stop();
                    }
                }
                StartOutcome::AlreadyRunning
            }
        }
    }

    /// Stop everything: sampler thread, lifecycle thread, notification
    /// registration.
    ///
    /// Idempotent. A second call returns immediately, which is what makes
    /// "page reloaded, close the old one" safe.
    pub fn stop(&mut self) {
        if !self.shared.running.swap(false, Ordering::SeqCst) {
            // Already stopped. Still clear a stray handle if one is left.
            if let Some(handle) = self.sampler.take() {
                let _ = handle.join();
            }
            return;
        }
        // Bump the generation so a sampler that is somehow still alive gives up
        // at its next tick rather than writing into the next run's state.
        self.shared.generation.fetch_add(1, Ordering::SeqCst);

        if let Some(handle) = self.sampler.take() {
            let _ = handle.join();
        }

        #[cfg(windows)]
        {
            if let Some(mut monitor) = self.lifecycle.take() {
                monitor.stop();
            }
        }
        if let Ok(mut guard) = self.shared.snapshot.lock() {
            *guard = None;
        }
        if let Ok(mut guard) = self.shared.pending_events.lock() {
            guard.clear();
        }
    }

    /// Feed a lifecycle event from outside the OS notification path.
    ///
    /// Safe to call from a UI callback: it only pushes onto a bounded queue. The
    /// sampler applies it on its next tick.
    pub fn push_event(&self, event: SessionEvent, at_ms: u64) {
        self.shared.push_event(event, at_ms);
    }
}

impl Drop for ContextService {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{MockClock, StudyApp};

    /// The single-sampler guard is process-wide by design, so tests that start a
    /// sampler cannot run concurrently without fighting over the one slot. This
    /// lock serialises them; it is a test harness concern, not a product one.
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn serialised() -> std::sync::MutexGuard<'static, ()> {
        SERIAL.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// A source that always reports a study application.
    struct SteadyStudy {
        clock: MockClock,
        app: StudyApp,
    }

    impl ContextSource for SteadyStudy {
        fn sample(&mut self) -> ContextSample {
            ContextSample::studying(&self.clock, self.app)
        }
    }

    fn fast(client: &mut ContextService) -> StartOutcome {
        client.start_with(Box::new(SteadyStudy {
            clock: MockClock::at_midnight("2026-12-06"),
            app: StudyApp::VsCode,
        }))
    }

    #[test]
    fn starting_twice_yields_one_sampler() {
        let _guard = serialised();
        let mut service = ContextService::new(SceneConfig::default(), Duration::from_millis(20));
        assert_eq!(fast(&mut service), StartOutcome::Started);
        // A second call on the same instance is refused...
        assert_eq!(fast(&mut service), StartOutcome::AlreadyRunning);
        // ...and a second instance is refused too, because the counter is global.
        let mut other = ContextService::new(SceneConfig::default(), Duration::from_millis(20));
        assert_eq!(fast(&mut other), StartOutcome::AlreadyRunning);
        service.stop();
        other.stop();
        assert_eq!(ServiceStats::read().live_samplers, 0);
    }

    #[test]
    fn a_running_service_publishes_verdicts() {
        let _guard = serialised();
        let mut service = ContextService::new(SceneConfig::default(), Duration::from_millis(20));
        fast(&mut service);
        // Wait for a few ticks.
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while std::time::Instant::now() < deadline && service.sample_count() < 3 {
            std::thread::sleep(Duration::from_millis(10));
        }
        let snapshot = service.snapshot().expect("a verdict should be published");
        assert!(
            snapshot.verdict.scene == crate::context::Scene::Idle,
            "a mock clock does not advance, so the debounce cannot elapse: {:?}",
            snapshot.verdict
        );
        assert!(snapshot.samples >= 3);
        service.stop();
    }

    #[test]
    fn stop_clears_the_verdict_and_the_thread() {
        let _guard = serialised();
        let mut service = ContextService::new(SceneConfig::default(), Duration::from_millis(20));
        fast(&mut service);
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while std::time::Instant::now() < deadline && service.sample_count() == 0 {
            std::thread::sleep(Duration::from_millis(10));
        }
        service.stop();
        assert!(service.snapshot().is_none());
        assert!(!service.is_running());
        assert_eq!(ServiceStats::read().live_samplers, 0);
    }

    #[test]
    fn thirty_start_stop_cycles_never_exceed_one_sampler() {
        let _guard = serialised();
        let mut service = ContextService::new(SceneConfig::default(), Duration::from_millis(5));
        let before = ServiceStats::read();
        for _ in 0..30 {
            let _ = fast(&mut service);
            std::thread::sleep(Duration::from_millis(2));
            service.stop();
            assert!(
                ServiceStats::read().live_samplers <= 1,
                "a sampler outlived its stop"
            );
        }
        let after = ServiceStats::read();
        assert_eq!(after.live_samplers, 0);
        assert!(after.peak_samplers <= 1, "peak was {}", after.peak_samplers);
        assert!(after.total_starts >= before.total_starts + 30);
    }

    #[test]
    fn events_pushed_from_a_callback_are_applied_by_the_sampler() {
        let _guard = serialised();
        struct Counting {
            clock: MockClock,
            samples: u64,
        }
        impl ContextSource for Counting {
            fn sample(&mut self) -> ContextSample {
                self.samples += 1;
                // Real time moves; a frozen clock would make every sample look
                // stale relative to the event and test nothing.
                self.clock.advance(1_000);
                ContextSample::studying(&self.clock, StudyApp::VsCode)
            }
        }
        let mut service = ContextService::new(SceneConfig::default(), Duration::from_millis(10));
        service.start_with(Box::new(Counting {
            clock: MockClock::at_midnight("2026-12-06"),
            samples: 0,
        }));
        service.push_event(SessionEvent::Lock, 1_000);
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let mut applied = 0;
        let mut paused = false;
        while std::time::Instant::now() < deadline {
            if let Some(snapshot) = service.snapshot() {
                applied = snapshot.events_applied;
                if applied > 0 && snapshot.verdict.scene == crate::context::Scene::Paused {
                    paused = true;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        service.stop();
        assert!(applied > 0, "the queued event was never applied");
        assert!(paused, "a lock must pause the scene once a fresh sample arrives");
    }
}
