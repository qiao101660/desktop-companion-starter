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
//! No persistence and no presentation. The sampler reads a sample, applies
//! lifecycle events, classifies, feeds the verdict to the study tracker and
//! publishes both. It never re-derives timing from the clock: the tracker is the
//! only accumulator, and it is driven exclusively by [`SceneVerdict`].

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::scene::{SceneClassifier, SceneConfig, SceneVerdict, SessionEvent};
use super::tracker::{StudyTracker, TimerCue, TrackerCommand, TrackerConfig, TrackerSnapshot};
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
    /// The study timer as of this sample. `None` before the first sample.
    pub timer: Option<TrackerSnapshot>,
    /// Cues raised on this very tick.
    ///
    /// The service also queues them for a polling consumer ([`ContextService::take_cues`]),
    /// but a pushed consumer — the panel — needs them attached to the snapshot
    /// they arrived with. Without this the panel would have to poll a second
    /// channel and could show a reminder one tick out of step with the timer it
    /// belongs to.
    pub pending_cues: Vec<TimedCue>,
}

/// A cue emitted by the tracker, with the moment it fired.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimedCue {
    pub cue: TimerCue,
    pub at_ms: u64,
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
    /// Commands from the UI to the tracker. The tracker itself lives on the
    /// sampler thread, so it is never under contention.
    pending_commands: Mutex<Vec<(TrackerCommand, u64)>>,
    /// Cues the tracker has raised, waiting to be shown. Bounded; the consumer
    /// drains this each frame.
    cues: Mutex<Vec<TimedCue>>,
    /// Completion-event ids the writer has committed, waiting for the sampler to
    /// acknowledge them against the tracker.
    ///
    /// The tracker is owned by the sampler thread, so an id cannot be removed
    /// from its queue by the thread that wrote the row. It goes through this
    /// queue instead and is applied at the top of the next tick.
    pending_acks: Mutex<Vec<u64>>,
    config: SceneConfig,
    tracker_config: TrackerConfig,
    interval: Duration,
    /// The number the tracker's first completion event should carry.
    ///
    /// Comes from the history store's persisted serial, so an id is never reused
    /// across launches. One here is right for the probe and for the tests, which
    /// start from an empty store every run. Atomic because the sampler reads it
    /// after `start` has handed `Shared` to the thread.
    first_event_seq: AtomicU64,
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

    fn push_command(&self, command: TrackerCommand, at_ms: u64) {
        if let Ok(mut guard) = self.pending_commands.lock() {
            if guard.len() >= 32 {
                guard.remove(0);
            }
            guard.push((command, at_ms));
        }
    }

    fn push_cue(&self, cue: TimerCue, at_ms: u64) {
        if let Ok(mut guard) = self.cues.lock() {
            // A UI that never drains must not turn this into a leak. Two
            // reminders per round is the realistic ceiling; sixteen is slack.
            if guard.len() >= 16 {
                guard.remove(0);
            }
            guard.push(TimedCue { cue, at_ms });
        }
    }

    /// Queue a committed completion event for acknowledgement.
    fn push_acks(&self, ids: Vec<u64>) {
        if ids.is_empty() {
            return;
        }
        if let Ok(mut guard) = self.pending_acks.lock() {
            // Bounded for the same reason `cues` is: a consumer that stops
            // draining must not turn this into a leak. Duplicates are harmless —
            // acknowledging an id twice is a no-op — so clearing is safe.
            if guard.len() > 256 {
                guard.clear();
            }
            guard.extend(ids);
        }
    }
}

/// Owns the one sampling task.
pub struct ContextService {
    shared: Arc<Shared>,
    sampler: Option<std::thread::JoinHandle<()>>,
    /// Called after every publish, on the sampler thread.
    ///
    /// A callback rather than another queue because the consumer (the panel's
    /// state) wants *every* tick in order and wants it now; a queue would need
    /// the same drain loop on a second thread to achieve the same thing. The
    /// callback must be cheap — it is called 0.2 times a second, and it is
    /// allowed to lock, but not to do IO.
    observer: Option<Box<dyn Fn(&ServiceSnapshot) + Send>>,
    #[cfg(windows)]
    lifecycle: Option<super::LifecycleMonitor>,
}

impl ContextService {
    pub fn new(config: SceneConfig, interval: Duration) -> Self {
        Self::with_tracker(config, TrackerConfig::default(), interval)
    }

    /// Construct with an explicit timer configuration.
    ///
    /// The probe uses this to shrink the 45-minute target to a few seconds, so
    /// the whole round can be replayed without waiting.
    pub fn with_tracker(
        config: SceneConfig,
        tracker_config: TrackerConfig,
        interval: Duration,
    ) -> Self {
        Self {
            shared: Arc::new(Shared {
                running: AtomicBool::new(false),
                generation: AtomicU64::new(0),
                samples: AtomicU64::new(0),
                events_applied: AtomicU64::new(0),
                snapshot: Mutex::new(None),
                pending_events: Mutex::new(Vec::new()),
                pending_commands: Mutex::new(Vec::new()),
                cues: Mutex::new(Vec::new()),
                pending_acks: Mutex::new(Vec::new()),
                config,
                tracker_config,
                interval,
                first_event_seq: AtomicU64::new(1),
            }),
            sampler: None,
            observer: None,
            #[cfg(windows)]
            lifecycle: None,
        }
    }

    /// Install a callback for every published snapshot.
    ///
    /// Must be called before `start`; a running sampler has already captured the
    /// callback it uses, and replacing it mid-run would silently drop ticks.
    pub fn set_observer(&mut self, observer: Box<dyn Fn(&ServiceSnapshot) + Send>) {
        self.observer = Some(observer);
    }

    /// Seed the tracker's completion-event numbering.
    ///
    /// Must be called before `start`, like `set_observer`: the tracker is built
    /// once, on the sampler thread, from what this struct holds at that moment.
    /// The one caller is `AwarenessState`, which passes the history store's
    /// persisted serial so an event id is unique across restarts.
    pub fn set_event_serial(&mut self, first_event_seq: u64) {
        self.shared
            .first_event_seq
            .store(first_event_seq.max(1), Ordering::SeqCst);
    }

    /// A handle the observer can use to acknowledge committed completion events.
    ///
    /// Returned as a closure rather than exposing `Shared` so the writer cannot
    /// touch anything else: the only thing the observer thread is allowed to do
    /// to the tracker is say "these ids are durable".
    pub fn ack_sink(&self) -> Box<dyn Fn(Vec<u64>) + Send> {
        let shared = self.shared.clone();
        Box::new(move |ids: Vec<u64>| shared.push_acks(ids))
    }

    /// Send a command to the study tracker.
    ///
    /// The timestamp is the caller's: the tracker treats it exactly like a
    /// sample timestamp, so a command that arrives out of order is rejected by
    /// the same guards that reject an out-of-order sample.
    pub fn send(&self, command: TrackerCommand, at_ms: u64) {
        self.shared.push_command(command, at_ms);
    }

    /// Take the cues raised since the last call.
    ///
    /// Draining rather than peeking is what makes each reminder show exactly
    /// once even if the UI repaints at a different rate than the sampler runs.
    pub fn take_cues(&self) -> Vec<TimedCue> {
        self.shared
            .cues
            .lock()
            .map(|mut guard| std::mem::take(&mut *guard))
            .unwrap_or_default()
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
        let first_event_seq = shared.first_event_seq.load(Ordering::SeqCst);
        let mut tracker = StudyTracker::with_event_serial(shared.tracker_config, first_event_seq);
        let mut source = source;
        let observer = self.observer.take();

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

                    // Cues raised during this tick, collected once so both the
                    // polling queue and the pushed snapshot see the same list.
                    let mut tick_cues: Vec<TimedCue> = Vec::new();

                    // Commands from the UI. Each carries its own timestamp so
                    // the tracker can order it against the samples.
                    let commands: Vec<(TrackerCommand, u64)> = shared
                        .pending_commands
                        .lock()
                        .map(|mut guard| std::mem::take(&mut *guard))
                        .unwrap_or_default();
                    for (command, at_ms) in commands {
                        if let Some(cue) = tracker.command(command, at_ms) {
                            shared.push_cue(cue.clone(), at_ms);
                            tick_cues.push(TimedCue { cue, at_ms });
                        }
                    }

                    let sample: ContextSample = source.sample();
                    let verdict = classifier.observe(&sample);

                    // The tracker consumes the verdict through `accruable_ms`
                    // and nothing else. It never sees the sample, so it cannot
                    // re-query the foreground window or the idle time even by
                    // accident.
                    if let Some(cue) = tracker.observe(super::tracker::TrackerInput::from_verdict(&verdict)) {
                        shared.push_cue(cue.clone(), verdict.at_ms);
                        tick_cues.push(TimedCue { cue, at_ms: verdict.at_ms });
                    }

                    // Acknowledgements for rounds whose row committed on this
                    // tick. Read *after* `observe`, because the observer that
                    // writes the rows has just run on the previous tick's
                    // callback and its verdict became visible here.
                    //
                    // Applied after `snapshot()` below would be one tick too
                    // late for the queue to shrink before a caller reads it, so
                    // it is applied right here, before the snapshot is taken.
                    let acks: Vec<u64> = shared
                        .pending_acks
                        .lock()
                        .map(|mut guard| std::mem::take(&mut *guard))
                        .unwrap_or_default();
                    for id in acks {
                        tracker.acknowledge(id);
                    }

                    let timer = tracker.snapshot();

                    TOTAL_SAMPLES.fetch_add(1, Ordering::SeqCst);
                    let samples = shared.samples.fetch_add(1, Ordering::SeqCst) + 1;
                    let published = ServiceSnapshot {
                        verdict,
                        events_applied: shared.events_applied.load(Ordering::SeqCst),
                        samples,
                        timer: Some(timer),
                        pending_cues: tick_cues,
                    };
                    // The observer runs before `publish` so that a consumer woken
                    // by the shared snapshot cannot observe a newer one than the
                    // callback was told about. Publishing after the callback keeps
                    // the two orders identical.
                    if let Some(observer) = observer.as_ref() {
                        observer(&published);
                    }
                    shared.publish(published);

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

/// The single-sampler guard is process-wide by design, so any test that starts a
/// sampler — here or in a sibling module — cannot run concurrently with another
/// without fighting over the one slot. This lock serialises them. It is a test
/// harness concern, not a product one, so it lives outside `tests` and is only
/// compiled for tests.
#[cfg(test)]
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
pub(crate) fn test_lock() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{MockClock, StudyApp};

    fn serialised() -> std::sync::MutexGuard<'static, ()> {
        test_lock()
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

    /// A source whose clock advances a full second on every sample.
    struct TickingStudy {
        clock: MockClock,
        app: StudyApp,
        at_ms: u64,
    }

    impl ContextSource for TickingStudy {
        fn sample(&mut self) -> ContextSample {
            self.clock.advance(1_000);
            self.at_ms += 1_000;
            ContextSample::studying(&self.clock, self.app)
        }
    }

    #[test]
    fn the_service_publishes_the_timer_alongside_the_verdict() {
        let _guard = serialised();
        let mut service = ContextService::with_tracker(
            SceneConfig::default(),
            // A target long enough that `running` is observable as a state
            // rather than a single sample. The timer's own arithmetic is
            // covered in `tracker.rs`; this test only proves the plumbing.
            TrackerConfig {
                focus_seconds: 30,
                ..TrackerConfig::default()
            },
            Duration::from_millis(5),
        );
        service.start_with(Box::new(TickingStudy {
            clock: MockClock::at_midnight("2026-12-06"),
            app: StudyApp::VsCode,
            at_ms: 1_000_000,
        }));

        // The debounce is ten samples, then thirty seconds of credit take
        // about forty more.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut saw_running = false;
        while std::time::Instant::now() < deadline {
            if let Some(snapshot) = service.snapshot() {
                if let Some(timer) = snapshot.timer {
                    if timer.state == crate::context::TimerState::Running {
                        saw_running = true;
                    }
                    if timer.state == crate::context::TimerState::BreakDue {
                        break;
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let cues = service.take_cues();
        service.stop();

        assert!(saw_running, "the timer must reach `running`");        assert!(
            matches!(
                cues.first().map(|timed| &timed.cue),
                Some(TimerCue::BreakDue { .. })
            ),
            "reaching the target must raise exactly one reminder, got {cues:?}"
        );
        assert!(
            service.take_cues().is_empty(),
            "draining must leave the queue empty"
        );
    }

    #[test]
    fn a_command_reaches_the_tracker_through_the_queue() {
        let _guard = serialised();
        let mut service = ContextService::with_tracker(
            SceneConfig::default(),
            TrackerConfig::default(),
            Duration::from_millis(5),
        );
        service.start_with(Box::new(TickingStudy {
            clock: MockClock::at_midnight("2026-12-06"),
            app: StudyApp::VsCode,
            at_ms: 1_000_000,
        }));

        // Let the round open, then tell it to stop.
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        let mut opened = false;
        let mut last_seen = String::new();
        while std::time::Instant::now() < deadline {
            if let Some(snapshot) = service.snapshot() {
                last_seen = format!(
                    "samples={} scene={:?} timer={:?}",
                    snapshot.samples, snapshot.verdict.scene, snapshot.timer
                );
                if snapshot.timer.is_some_and(|timer| timer.round_id.is_some()) {
                    opened = true;
                    break;
                }
            } else {
                last_seen = format!("no snapshot, count={}", service.sample_count());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(opened, "a round should have opened; last seen: {last_seen}");

        // A timestamp far ahead: the tracker orders commands against samples.
        service.send(TrackerCommand::FinishRound, u64::MAX / 2);
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        let mut finished = 0;
        let mut stopped = false;
        while std::time::Instant::now() < deadline {
            if let Some(snapshot) = service.snapshot() {
                if let Some(timer) = snapshot.timer {
                    finished = timer.completed_sessions;
                    // The IDE keeps the foreground for the whole run, so the
                    // gate holds the tracker at `stopped`: that state is now
                    // observable, and it is the thing worth asserting.
                    stopped = timer.state == crate::context::TimerState::Stopped;
                    if finished > 0 && stopped {
                        break;
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        service.stop();
        assert!(finished > 0, "FinishRound must reach the tracker");
        assert!(
            stopped,
            "and the tracker must stay stopped while the IDE stays in front"
        );
    }
}
