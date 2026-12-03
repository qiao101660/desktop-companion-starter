//! Foreground sensor probe.
//!
//! Modes:
//!
//! * *(default)* — print one reading per second, so the window in front can be
//!   switched by hand and the recognition observed live.
//! * `--once` — a single reading, for scripting.
//! * `--self` — how this very process is classified by file name.
//! * `--whitelist` — the five recognised applications and their file names.
//! * `--classify --hwnd N [--self-pid P]` — classify a specific window as if it
//!   were in front. Used by the self-window suite against a window it created.
//! * `--grace-timeline --grace S` — replay a fixed self-window timeline through
//!   the production grace rule and print each step's verdict.
//! * `--scene-timeline --scenario NAME` — replay a scripted timeline through the
//!   real scene classifier and print one verdict per sample. Scenarios:
//!   `debounce`, `switch`, `self-window`, `idle`, `fullscreen`, `anomaly`,
//!   `priority`.
//! * `--track-timeline --scenario NAME` — replay a scripted timeline through the
//!   real classifier *and* the real study timer, printing only state changes and
//!   reminders. Scenarios: `boundary`, `snooze`, `break`, `pause`, `switch`,
//!   `gap`, `finish`. A 45-minute round replays in milliseconds.
//! * `--restart-gate-timeline --scenario NAME` — replay the same classifier and
//!   timer, printing a line only when the restart gate, the foreground
//!   stability or the timer state changes. Scenarios: `manual-finish`,
//!   `stable-other`, `quick-return`, `stable-return`, `self-window`, `unknown`,
//!   `fullscreen`, `manual-start`, `app-switch`.
//! * `--lifecycle` — start the real session-notification window, post the six
//!   lifecycle messages to it, and report what the window procedure delivered.
//! * `--service-cycles N` — start and stop the production sampling service N
//!   times, reporting the single-task counters afterwards.
//! * `--scene-once` — one live sample classified by the real classifier.
//!
//! Output is JSON per line so a result can be pasted into a report without
//! further parsing. Only the executable basename of the foreground window
//! appears; no window title, path or content is read.

use desktop_companion_lib::context::{
    ensure_dpi_aware, process_basename, Clock, ContextSample, ContextService, ContextSource,
    Foreground, ForegroundStability, GreetingGate, LifecycleMonitor, MockClock, PauseReason,
    RestartGate, Scene, SceneClassifier, SceneConfig, SceneReason, SceneVerdict, SelfWindowGrace,
    SelfWindowState, ServiceStats, SessionEvent, SessionState, StudyApp, StudyTracker,
    TimedSessionEvent, TimerCue, TimerState, TrackerCommand, TrackerConfig, TrackerInput,
    WindowsContextSource,
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| args.iter().any(|arg| arg == flag);
    let value = |flag: &str| -> Option<String> {
        let index = args.iter().position(|arg| arg == flag)?;
        args.get(index + 1).cloned()
    };

    // Established before any geometry is measured; without it a scaled display
    // reports monitor rectangles in a different coordinate space.
    ensure_dpi_aware();

    if has("--whitelist") {
        for app in StudyApp::ALL {
            println!(
                "{{\"id\":\"{}\",\"name\":\"{}\",\"exe\":{:?}}}",
                app.id(),
                app.display_name(),
                app.exe_names()
            );
        }
        return;
    }

    if has("--self") {
        let pid = std::process::id();
        let exe = process_basename(pid);
        let app = exe.as_deref().and_then(StudyApp::from_exe);
        println!(
            "{{\"pid\":{},\"exe\":{},\"app\":{}}}",
            pid,
            json_string(exe.as_deref()),
            json_string(app.map(|app| app.id()))
        );
        return;
    }

    if let Some(raw_hwnd) = value("--hwnd") {
        let hwnd: isize = match parse_number(&raw_hwnd) {
            Some(value) => value,
            None => {
                eprintln!("--hwnd expects a number, got {raw_hwnd}");
                std::process::exit(2);
            }
        };
        let self_pid = match value("--self-pid") {
            Some(raw) => match raw.parse::<u32>() {
                Ok(pid) => pid,
                Err(_) => {
                    eprintln!("--self-pid expects a u32, got {raw}");
                    std::process::exit(2);
                }
            },
            None => std::process::id(),
        };

        let read = WindowsContextSource::classify_window(hwnd, self_pid);
        println!(
            "{{\"hwnd\":{},\"selfPid\":{},\"foreground\":{},\"exe\":{},\"fullscreen\":{}}}",
            hwnd,
            self_pid,
            describe(read.foreground, read.exe.as_deref()),
            json_string(read.exe.as_deref()),
            read.fullscreen
        );
        return;
    }

    if has("--scene-timeline") {
        let scenario = value("--scenario").unwrap_or_else(|| "debounce".to_string());
        if !scene_timeline(&scenario) {
            eprintln!("unknown scenario: {scenario}");
            std::process::exit(2);
        }
        return;
    }

    if has("--restart-gate-timeline") {
        let scenario = value("--scenario").unwrap_or_else(|| "manual-finish".to_string());
        if !restart_gate_timeline(&scenario) {
            eprintln!("unknown scenario: {scenario}");
            std::process::exit(2);
        }
        return;
    }

    if has("--track-timeline") {
        let scenario = value("--scenario").unwrap_or_else(|| "boundary".to_string());
        if !track_timeline(&scenario) {
            eprintln!("unknown scenario: {scenario}");
            std::process::exit(2);
        }
        return;
    }

    if has("--grace-timeline") {
        let grace = value("--grace")
            .and_then(|raw| raw.parse::<u64>().ok())
            .unwrap_or(30);
        grace_timeline(grace);
        return;
    }

    // Real lifecycle thread: registers with the OS, then feeds the registered
    // window procedure the same messages the session manager would send. This is
    // the only mode that exercises registration and the message pump together.
    if has("--lifecycle") {
        lifecycle_round_trip();
        return;
    }

    // Real sampling service: start and stop the production service N times
    // against the production Windows source.
    if let Some(raw) = value("--service-cycles") {
        let cycles = raw.parse::<u32>().unwrap_or(30);
        service_cycles(cycles);
        return;
    }

    // Two instances at once: only one may sample.
    if has("--service-twins") {
        service_twins();
        return;
    }

    // Sustained run of the production service, for smoke and resource numbers.
    if has("--service-run") {
        let seconds = value("--seconds")
            .and_then(|raw| raw.parse::<u64>().ok())
            .unwrap_or(10);
        let interval = value("--interval")
            .and_then(|raw| raw.parse::<u64>().ok())
            .unwrap_or(1_000);
        service_run(seconds, interval);
        return;
    }

    // A burst of events with nobody draining: proves the callback does not wait.
    if let Some(raw) = value("--lifecycle-flood") {
        let count = raw.parse::<usize>().unwrap_or(200);
        lifecycle_flood(count);
        return;
    }

    // One live sample through the real classifier: the only mode where the
    // sensor, the classifier and the verdict are wired together end to end.
    if has("--scene-once") {
        let mut source = WindowsContextSource::with_system_clock();
        let sample = source.sample();
        print_sample(&sample);
        let mut classifier = SceneClassifier::new(SceneConfig::default());
        let verdict = classifier.observe(&sample);
        print_verdict(&verdict);
        return;
    }

    // Continuous live classification: proves the debounce against the real
    // foreground and the real idle counter rather than against a script.
    if has("--live-scene") {
        let seconds = value("--seconds")
            .and_then(|raw| raw.parse::<u64>().ok())
            .unwrap_or(12);
        live_scene(seconds);
        return;
    }

    let mut source = WindowsContextSource::with_system_clock();
    loop {
        let sample = source.sample();
        print_sample(&sample);

        if has("--once") {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(1000));
    }
}

/// Sample the live foreground once per second and classify each reading.
///
/// The sample is printed before its verdict so a reader can tell *why* a scene
/// was reported, and so a suite can notice when the foreground moved mid-run
/// and refuse to draw a conclusion from it.
fn live_scene(seconds: u64) {
    let mut source = WindowsContextSource::with_system_clock();
    let mut classifier = SceneClassifier::new(SceneConfig::default());
    for _ in 0..seconds {
        let sample = source.sample();
        print_sample(&sample);
        let verdict = classifier.observe(&sample);
        print_verdict(&verdict);
        std::thread::sleep(std::time::Duration::from_millis(1000));
    }
}

fn print_sample(sample: &ContextSample) {
    println!(
        "{{\"atMs\":{},\"day\":\"{}\",\"foreground\":{},\"idleMs\":{},\"idleKnown\":{},\"fullscreen\":{},\"session\":\"{}\"}}",
        sample.at_ms,
        sample.local_day,
        describe(sample.foreground, sample.exe.as_deref()),
        sample.idle_ms,
        sample.idle_known,
        sample.fullscreen,
        session_name(sample.session)
    );
}

/// Replay a fixed self-window scenario through the real rule.
///
/// Timeline in seconds: our window at 0, 10, 29, 30, 31; a study application at
/// 45; our window again at 46 and 80. The last steps matter: looking at a study
/// window ends the stretch, so the visit at 46 starts from zero rather than
/// resuming at 31 s.
fn grace_timeline(grace_seconds: u64) {
    let clock = MockClock::at_midnight("2026-12-05");
    let mut grace = SelfWindowGrace::new(grace_seconds);
    let mut gate = GreetingGate::new(120);
    let mut last_seconds = 0u64;

    let plan: [(u64, Option<StudyApp>); 10] = [
        (0, None),
        (10, None),
        (29, None),
        (30, None),
        (31, None),
        (45, Some(StudyApp::VsCode)),
        (46, None),
        (50, Some(StudyApp::VsCode)),
        (80, None),
        (120, None),
    ];

    for (seconds, study) in plan {
        clock.advance((seconds - last_seconds) * 1_000);
        last_seconds = seconds;

        let sample = match study {
            Some(app) => ContextSample::studying(&clock, app),
            None => ContextSample::on(&clock, Foreground::SelfWindow),
        };

        let state = grace.observe(&sample);
        let greeted = gate.allows(&sample);
        let (state_name, held) = match state {
            SelfWindowState::NotSelf => ("not_self", None),
            SelfWindowState::WithinGrace { held_ms } => ("within_grace", Some(held_ms)),
            SelfWindowState::BeyondGrace { held_ms } => ("beyond_grace", Some(held_ms)),
        };

        println!(
            "{{\"atMs\":{},\"foreground\":{},\"state\":\"{}\",\"heldMs\":{},\"sessionContinues\":{},\"greeted\":{}}}",
            sample.at_ms,
            describe(sample.foreground, sample.exe.as_deref()),
            state_name,
            match held {
                Some(ms) => ms.to_string(),
                None => "null".to_string(),
            },
            // Our own window only interrupts a session once the tolerance is up.
            !matches!(state, SelfWindowState::BeyondGrace { .. }),
            greeted
        );
    }
}

fn parse_number(raw: &str) -> Option<isize> {
    if let Some(hex) = raw.strip_prefix("0x") {
        isize::from_str_radix(hex, 16).ok()
    } else {
        raw.parse().ok()
    }
}

fn describe(foreground: Foreground, exe: Option<&str>) -> String {
    match foreground {
        Foreground::Study(app) => format!(
            "{{\"kind\":\"study\",\"id\":\"{}\",\"name\":\"{}\",\"exe\":\"{}\"}}",
            app.id(),
            app.display_name(),
            exe.unwrap_or("")
        ),
        Foreground::SelfWindow => "{\"kind\":\"self_window\"}".to_string(),
        Foreground::Other => format!(
            "{{\"kind\":\"other\",\"exe\":{}}}",
            match exe {
                Some(name) => format!("\"{name}\""),
                None => "null".to_string(),
            }
        ),
        Foreground::Unknown => "{\"kind\":\"unknown\"}".to_string(),
    }
}

fn session_name(session: SessionState) -> &'static str {
    match session {
        SessionState::Active => "active",
        SessionState::Locked => "locked",
        SessionState::Suspended => "suspended",
        SessionState::Unknown => "unknown",
    }
}

fn json_string(value: Option<&str>) -> String {
    match value {
        Some(text) => format!("\"{text}\""),
        None => "null".to_string(),
    }
}

/// One step of a replay: a sample to classify, or a lifecycle event to apply.
enum Step {
    Sample(ContextSample),
    Event(SessionEvent, u64),
}

/// A scripted timeline on a mock clock.
struct Script {
    clock: MockClock,
    steps: Vec<Step>,
    last_second: u64,
}

impl Script {
    fn new() -> Self {
        Self {
            clock: MockClock::at_midnight("2026-12-06"),
            steps: Vec::new(),
            last_second: 0,
        }
    }

    /// Place a sample at an absolute second.
    ///
    /// The clock is moved **first** and the sample built from it afterwards, so
    /// every sample carries the timestamp of its own second. Building the sample
    /// before the advance would stamp it with the previous position, shifting
    /// the whole timeline one second late — and the 8 s / 10 s boundary would
    /// then never be reached at the second it claims to test.
    fn at(&mut self, second: u64, build: impl FnOnce(&MockClock) -> ContextSample) {
        let delta = second.saturating_sub(self.last_second);
        if delta > 0 {
            self.clock.advance(delta * 1_000);
        }
        self.last_second = second;
        let sample = build(&self.clock);
        self.steps.push(Step::Sample(sample));
    }

    /// A study application sampled once per second from second 0 to `seconds`.
    fn stable_study(&mut self, seconds: u64) {
        for second in 0..=seconds {
            self.study(second, StudyApp::VsCode);
        }
    }

    fn study(&mut self, second: u64, app: StudyApp) {
        self.at(second, |clock| ContextSample::studying(clock, app));
    }

    fn idle(&mut self, second: u64, app: StudyApp, idle_ms: u64) {
        self.at(second, |clock| {
            ContextSample::studying(clock, app).with_idle_ms(idle_ms)
        });
    }

    fn fullscreen(&mut self, second: u64, app: StudyApp) {
        self.at(second, |clock| {
            ContextSample::studying(clock, app).with_fullscreen(true)
        });
    }

    /// A non-whitelisted application in front.
    fn other(&mut self, second: u64) {
        self.at(second, |clock| ContextSample::on(clock, Foreground::Other));
    }

    /// Our own window in front.
    fn self_window(&mut self, second: u64) {
        self.at(second, |clock| {
            ContextSample::on(clock, Foreground::SelfWindow)
        });
    }

    /// The foreground could not be resolved at all.
    fn unknown(&mut self, second: u64) {
        self.at(second, |clock| {
            ContextSample::on(clock, Foreground::Unknown)
        });
    }

    fn event(&mut self, event: SessionEvent) {
        let at_ms = self.clock.monotonic_ms();
        self.steps.push(Step::Event(event, at_ms));
    }

    fn replay(self) -> bool {
        let mut classifier = SceneClassifier::new(SceneConfig::default());
        for step in self.steps {
            match step {
                Step::Sample(sample) => {
                    let verdict = classifier.observe(&sample);
                    print_verdict(&verdict);
                }
                Step::Event(event, at_ms) => {
                    classifier.on_session_event(event, at_ms);
                    println!(
                        "{{\"atMs\":{},\"event\":\"{}\"}}",
                        at_ms,
                        event_name(event)
                    );
                }
            }
        }
        true
    }
}

/// Send the six lifecycle events through the real registered window procedure.
///
/// This is the only mode that exercises the whole path: `WTSRegisterSessionNotification`
/// against the real session manager, a real message-only window on its own
/// thread, the real `WM_WTSSESSION_CHANGE` / `WM_POWERBROADCAST` decoding, and
/// the channel out of the window procedure. Nothing here simulates the OS — the
/// messages are posted to the window the OS itself would post to.
fn lifecycle_round_trip() {
    let mut monitor = LifecycleMonitor::start();
    let before = monitor.health();
    println!(
        "{{\"stage\":\"started\",\"registered\":{},\"window\":{},\"lastError\":{}}}",
        before.registered,
        before.window,
        match before.last_error {
            Some(code) => code.to_string(),
            None => "null".to_string(),
        }
    );

    let plan = [
        SessionEvent::Lock,
        SessionEvent::Suspend,
        SessionEvent::Resume,
        SessionEvent::Disconnect,
        SessionEvent::Connect,
        SessionEvent::Unlock,
    ];

    let mut posted = 0u32;
    for event in plan {
        if monitor.post_session_event(event) {
            posted += 1;
        }
    }

    // The window procedure runs on its own thread, so delivery is asynchronous.
    // Wait for all six, but never longer than five seconds: a hang here must
    // surface as a failed assertion, not as a hung suite.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut received: Vec<TimedSessionEvent> = Vec::new();
    while received.len() < plan.len() && std::time::Instant::now() < deadline {
        let batch = monitor.drain();
        if batch.is_empty() {
            std::thread::sleep(std::time::Duration::from_millis(10));
        } else {
            received.extend(batch);
        }
    }

    // Ordering matters: the classifier applies these in arrival order, and a
    // reordered lock/unlock pair would resume a session that is still locked.
    let ordered = plan
        .iter()
        .zip(received.iter())
        .all(|(expected, actual)| actual.event == *expected);
    let non_decreasing = received
        .windows(2)
        .all(|pair| pair[1].at_ms >= pair[0].at_ms);

    println!(
        "{{\"stage\":\"received\",\"posted\":{},\"events\":[{}],\"ordered\":{},\"timestampsMonotonic\":{}}}",
        posted,
        received
            .iter()
            .map(|timed| format!("\"{}\"", event_name(timed.event)))
            .collect::<Vec<_>>()
            .join(","),
        ordered,
        non_decreasing
    );

    monitor.stop();
    // A second stop must not unregister twice; unregistering a window that is
    // already gone is how a shutdown starts failing under load.
    monitor.stop();
    let after = monitor.health();
    println!(
        "{{\"stage\":\"stopped\",\"registered\":{},\"registrations\":{},\"unregistrations\":{},\"running\":{}}}",
        after.registered,
        after.registrations,
        after.unregistrations,
        monitor.is_running()
    );
}

/// Start and stop the production service `cycles` times.
///
/// Each cycle asks for a second sampler while the first is live, which must be
/// refused, and stops twice, which must be idempotent. The global counters are
/// reported so the suite can assert that no cycle ever produced two tasks.
fn service_cycles(cycles: u32) {
    let before = ServiceStats::read();
    let mut service = ContextService::new(
        SceneConfig::default(),
        std::time::Duration::from_millis(50),
    );

    let mut started = 0u32;
    let mut duplicates_refused = 0u32;
    let mut second_starts_accepted = 0u32;
    let mut cycles_with_samples = 0u32;
    let mut registered = false;

    for cycle in 0..cycles {
        if service.start().started() {
            started += 1;
        }
        // Whether the *service* owns a registered session watcher, not just the
        // standalone monitor: a service that samples without registering would
        // never hear about a lock.
        if cycle == 0 {
            registered = service
                .lifecycle_health()
                .map(|health| health.registered)
                .unwrap_or(false);
        }
        // A second start while the first is live: must be refused.
        if service.start().started() {
            second_starts_accepted += 1;
        } else {
            duplicates_refused += 1;
        }

        // Long enough for at least one tick at a 50 ms interval. The counter is
        // cumulative across cycles, so growth — not the reading — is the signal.
        let before_cycle = service.sample_count();
        std::thread::sleep(std::time::Duration::from_millis(90));
        if service.sample_count() > before_cycle {
            cycles_with_samples += 1;
        }

        service.stop();
        // Idempotent stop, as a page reload would do.
        service.stop();
    }

    let after = ServiceStats::read();
    println!(
        "{{\"cycles\":{},\"started\":{},\"duplicatesRefused\":{},\"secondStartsAccepted\":{},\"cyclesWithSamples\":{},\"samplesTotal\":{},\"sessionRegistered\":{},\"peakSamplers\":{},\"liveSamplers\":{},\"totalStarts\":{},\"totalSamples\":{},\"totalStartsDelta\":{},\"running\":{}}}",
        cycles,
        started,
        duplicates_refused,
        second_starts_accepted,
        cycles_with_samples,
        service.sample_count(),
        registered,
        after.peak_samplers,
        after.live_samplers,
        after.total_starts,
        after.total_samples,
        after.total_starts.saturating_sub(before.total_starts),
        service.is_running()
    );
}

/// Post many lifecycle events without draining, and time the posting.
///
/// The window procedure's only job is to timestamp and hand the event on. If it
/// waited for a consumer — a mutex held by the sampler, a blocking send, a
/// synchronous call into the UI — the posting thread would stall here. The
/// elapsed time is therefore a direct measurement of "the callback does not
/// block", not an assertion about the design.
fn lifecycle_flood(count: usize) {
    let mut monitor = LifecycleMonitor::start();
    let started = std::time::Instant::now();
    let mut posted = 0u32;
    for index in 0..count {
        let event = if index % 2 == 0 {
            SessionEvent::Lock
        } else {
            SessionEvent::Unlock
        };
        if monitor.post_session_event(event) {
            posted += 1;
        }
    }
    let post_ms = started.elapsed().as_millis();

    // Drain until the flood has come through, or give up after five seconds.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut delivered = 0usize;
    while delivered < count as usize && std::time::Instant::now() < deadline {
        let batch = monitor.drain();
        if batch.is_empty() {
            std::thread::sleep(std::time::Duration::from_millis(5));
        } else {
            delivered += batch.len();
        }
    }

    monitor.stop();
    println!(
        "{{\"requested\":{},\"posted\":{},\"postMs\":{},\"delivered\":{}}}",
        count, posted, post_ms, delivered
    );
}

/// Two service instances in one process, started in sequence.
///
/// The per-instance flag cannot catch this case: each instance is perfectly
/// entitled to think it is the only one. Only the process-level counter can
/// refuse the second, which is what keeps a page reload from leaving two
/// samplers running against one sensor.
fn service_twins() {
    let mut first = ContextService::new(
        SceneConfig::default(),
        std::time::Duration::from_millis(50),
    );
    let mut second = ContextService::new(
        SceneConfig::default(),
        std::time::Duration::from_millis(50),
    );

    let first_started = first.start().started();
    let second_started = second.start().started();
    let stats = ServiceStats::read();

    std::thread::sleep(std::time::Duration::from_millis(150));
    let first_samples = first.sample_count();
    let second_samples = second.sample_count();

    first.stop();
    second.stop();

    println!(
        "{{\"firstStarted\":{},\"secondStarted\":{},\"peakSamplers\":{},\"liveSamplers\":{},\"firstSamples\":{},\"secondSamples\":{},\"firstRunning\":{},\"secondRunning\":{}}}",
        first_started,
        second_started,
        stats.peak_samplers,
        stats.live_samplers,
        first_samples,
        second_samples,
        first.is_running(),
        second.is_running()
    );
}

/// This process's own CPU time and memory footprint.
///
/// Measured from inside so the number belongs to the sampling loop and nothing
/// else, and so it can be reproduced by anyone who runs the probe rather than
/// being a figure copied out of a one-off session.
mod usage {
    use std::mem;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }

    impl FileTime {
        /// 100 ns ticks to milliseconds.
        fn millis(self) -> f64 {
            let ticks = (u64::from(self.high) << 32) | u64::from(self.low);
            ticks as f64 / 10_000.0
        }
    }

    #[repr(C)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn GetProcessTimes(
            process: isize,
            creation: *mut FileTime,
            exit: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
        fn K32GetProcessMemoryInfo(
            process: isize,
            counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }

    pub struct Usage {
        pub cpu_ms: f64,
        pub peak_working_set: u64,
        pub working_set: u64,
    }

    pub fn read() -> Usage {
        unsafe {
            let process = GetCurrentProcess();
            let (mut creation, mut exit, mut kernel, mut user) = (
                FileTime::default(),
                FileTime::default(),
                FileTime::default(),
                FileTime::default(),
            );
            let times_ok =
                GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user) != 0;

            let mut counters = ProcessMemoryCounters {
                cb: mem::size_of::<ProcessMemoryCounters>() as u32,
                page_fault_count: 0,
                peak_working_set_size: 0,
                working_set_size: 0,
                quota_peak_paged_pool_usage: 0,
                quota_paged_pool_usage: 0,
                quota_peak_non_paged_pool_usage: 0,
                quota_non_paged_pool_usage: 0,
                pagefile_usage: 0,
                peak_pagefile_usage: 0,
            };
            let memory_ok = K32GetProcessMemoryInfo(process, &mut counters, counters.cb) != 0;

            Usage {
                cpu_ms: if times_ok {
                    kernel.millis() + user.millis()
                } else {
                    0.0
                },
                peak_working_set: if memory_ok {
                    counters.peak_working_set_size as u64
                } else {
                    0
                },
                working_set: if memory_ok {
                    counters.working_set_size as u64
                } else {
                    0
                },
            }
        }
    }
}

/// Run the production service for a fixed number of seconds.
///
/// Used both as a smoke test ("does the shipped wiring produce verdicts on its
/// own?") and as the workload for the resource measurement: the process cost of
/// this mode is the cost of the sampling loop with nothing else running.
fn service_run(seconds: u64, interval_ms: u64) {
    let mut service = ContextService::new(
        SceneConfig::default(),
        std::time::Duration::from_millis(interval_ms),
    );
    let before = usage::read();
    let started_at = std::time::Instant::now();
    let started = service.start();

    let deadline = started_at + std::time::Duration::from_secs(seconds);
    while std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    let snapshot = service.snapshot();
    let samples = service.sample_count();
    let health = service.lifecycle_health();
    service.stop();

    let after = usage::read();
    let wall_ms = started_at.elapsed().as_millis();
    let expected = seconds * 1_000 / interval_ms.max(1);
    let cpu_ms = (after.cpu_ms - before.cpu_ms).max(0.0);
    println!(
        "{{\"started\":{},\"seconds\":{},\"intervalMs\":{},\"samples\":{},\"expectedSamples\":{},\"ratePerSecond\":{},\"scene\":{},\"reason\":{},\"sessionRegistered\":{},\"running\":{},\"wallMs\":{},\"cpuMs\":{},\"cpuPercent\":{},\"peakWorkingSetMb\":{},\"workingSetMb\":{}}}",
        started.started(),
        seconds,
        interval_ms,
        samples,
        expected,
        if seconds == 0 { 0 } else { samples / seconds },
        json_string(snapshot.as_ref().map(|snap| snap.verdict.scene.as_str())),
        json_string(snapshot.as_ref().map(|snap| reason_name(snap.verdict.reason))),
        health.map(|h| h.registered).unwrap_or(false),
        service.is_running(),
        wall_ms,
        // Two decimals is the resolution GetProcessTimes gives at this scale.
        (cpu_ms * 100.0).round() / 100.0,
        if wall_ms == 0 {
            0.0
        } else {
            ((cpu_ms / wall_ms as f64) * 1000.0).round() / 10.0
        },
        (after.peak_working_set as f64 / 1_048_576.0 * 10.0).round() / 10.0,
        (after.working_set as f64 / 1_048_576.0 * 10.0).round() / 10.0
    );
}

/// Drives the real [`StudyTracker`] over a scripted timeline.
///
/// Same arrangement as [`scene_timeline`]: the real classifier produces the
/// verdicts and the real tracker consumes them, on a mock clock. Only state
/// changes and reminders are printed, so a forty-five-minute round fits on one
/// screen.
///
/// The scenarios are the boundaries the Day 3 acceptance calls out:
///
/// * `boundary` — 44:58, 45:00, then two more minutes.
/// * `snooze` — the reminder, a snooze, five minutes of study.
/// * `break` — accept a break, spend it, watch the round end.
/// * `pause` — a manual pause survives perfect context.
/// * `switch` — away and back: the debounce is earned twice.
/// * `gap` — an unobserved ten minutes is not credited.
fn track_timeline(scenario: &str) -> bool {
    let mut timeline = TrackTimeline::new();

    match scenario {
        // The headline boundary. 44:58 of credit, then one second, then one
        // more: the reminder must appear on the second that crosses 45:00 and
        // on no other.
        "boundary" => {
            timeline.study_until_minutes(44, 58);
            timeline.milestone("44:58");
            timeline.study_for_seconds(1);
            timeline.milestone("44:59");
            timeline.study_for_seconds(1);
            timeline.milestone("45:00");
            timeline.study_for_minutes(2);
            timeline.milestone("47:00 after the reminder");
        }
        // Snoozing re-arms the reminder five minutes of *study* later, not five
        // minutes of wall clock.
        "snooze" => {
            timeline.study_until_minutes(45, 0);
            timeline.milestone("45:00");
            timeline.command("snooze", TrackerCommand::SnoozeBreak);
            timeline.study_for_minutes(2);
            timeline.milestone("2 min of study");
            timeline.away_for_minutes(10);
            timeline.milestone("10 min away");
            // Straight to 50:00 of credit — five minutes past the snooze. The
            // reminder is due on the very sample that reaches it.
            timeline.study_until_minutes(50, 0);
            timeline.milestone("50:00 of credit (5 min past the snooze)");
        }
        // A break counts wall time, needs no input, and ends the round.
        "break" => {
            timeline.study_until_minutes(45, 0);
            timeline.command("accept", TrackerCommand::AcceptBreak);
            timeline.away_for_seconds(2 * 60);
            timeline.milestone("2:00 of break");
            timeline.away_for_seconds(3 * 60);
            timeline.milestone("5:00 of break");
        }
        // No context change of any kind: only the explicit resume lifts it.
        "pause" => {
            timeline.study_for_minutes(2);
            timeline.command("pause", TrackerCommand::Pause);
            timeline.study_for_minutes(2);
            timeline.milestone("2 min later, context perfect");
            timeline.command("resume", TrackerCommand::Resume);
            timeline.study_for_seconds(1);
            timeline.milestone("after resume");
        }
        // Away and back. The away time is not study, and the return has to
        // earn its ten seconds again.
        "switch" => {
            timeline.study_for_minutes(2);
            timeline.away_for_seconds(30);
            timeline.milestone("30 s away");
            timeline.study_for_seconds(10);
            timeline.milestone("10 s back (debounce)");
            timeline.study_for_seconds(1);
            timeline.milestone("11 s back (credited)");
        }
        // Ten minutes with no samples at all: the next sample is untrusted, so
        // nothing is back-filled.
        "gap" => {
            timeline.study_for_minutes(2);
            timeline.jump_seconds(600);
            timeline.milestone("ten minutes later");
            // Ten samples are the debounce; the eleventh is the first stable
            // one, exactly as after any other loss of context.
            timeline.study_for_seconds(11);
            timeline.milestone("after the fresh debounce");
        }
        // Our own window: held for the first thirty seconds (nothing credited),
        // then dropped past the tolerance.
        "self-window" => {
            timeline.study_for_minutes(2);
            timeline.milestone("2 min of study");
            timeline.self_window_for_seconds(20);
            timeline.milestone("20 s in our own window");
            timeline.self_window_for_seconds(20);
            timeline.milestone("40 s in our own window");
            timeline.study_for_seconds(11);
            timeline.milestone("11 s back in the IDE");
        }
        // The 299 s / 300 s idle boundary: study below it, a paused round at it.
        "idle" => {
            timeline.study_for_minutes(2);
            timeline.milestone("2 min of study");
            timeline.idle_for_seconds(1, 299_000);
            timeline.milestone("idle 299 s (still study)");
            timeline.idle_for_seconds(1, 300_000);
            timeline.milestone("idle 300 s (rest)");
        }
        // A round that ends deliberately, then study continues.
        "finish" => {
            timeline.study_for_minutes(3);
            timeline.command("finish", TrackerCommand::FinishRound);
            timeline.milestone("just after finishing");
            timeline.study_for_minutes(5);
            timeline.milestone("5 min later");
        }
        _ => return false,
    }

    timeline.summary();
    true
}

/// A timeline for the study timer.
struct TrackTimeline {
    at_ms: u64,
    clock: MockClock,
    classifier: SceneClassifier,
    tracker: StudyTracker,
    reminders: u32,
    finishes: u32,
    printed_state: Option<(TimerState, Option<String>, Option<PauseReason>)>,
    /// Last printed `(gate, stability, state, round)` for the gate timeline.
    printed_gate: Option<(
        RestartGate,
        ForegroundStability,
        TimerState,
        Option<String>,
    )>,
}

/// Scenario helpers. Not every one is used by every check — they exist so a new
/// check can describe its situation without writing a sample loop — so unused
/// ones are expected rather than dead.
#[allow(dead_code)]
impl TrackTimeline {
    fn new() -> Self {
        Self {
            // One second before the origin: the first sample has no
            // predecessor and credits nothing, so starting at zero would make
            // every script one second short.
            at_ms: 1_000_000u64.saturating_sub(1_000),
            clock: MockClock::at_midnight("2026-12-06"),
            classifier: SceneClassifier::new(SceneConfig::default()),
            tracker: StudyTracker::new(TrackerConfig::default()),
            reminders: 0,
            finishes: 0,
            printed_state: None,
            printed_gate: None,
        }
    }

    fn tick(&mut self, sample: ContextSample) {
        self.at_ms += 1_000;
        let sample = ContextSample {
            at_ms: self.at_ms,
            ..sample
        };
        let verdict = self.classifier.observe(&sample);
        if let Some(cue) = self.tracker.observe(TrackerInput::from_verdict(&verdict)) {
            self.report_cue(cue);
        }
        self.report_state_change();
    }

    fn study_for_seconds(&mut self, seconds: u64) {
        for _ in 0..seconds {
            self.tick(ContextSample::studying(&self.clock, StudyApp::VsCode));
        }
    }

    fn study_for_minutes(&mut self, minutes: u64) {
        self.study_for_seconds(minutes * 60);
    }

    /// Study until the round shows exactly `minutes:seconds` of credit.
    fn study_until_minutes(&mut self, minutes: u64, seconds: u64) {
        let target = (minutes * 60 + seconds) * 1_000;
        while self.tracker.focus_elapsed_ms() < target {
            self.tick(ContextSample::studying(&self.clock, StudyApp::VsCode));
        }
    }

    fn away_for_seconds(&mut self, seconds: u64) {
        for _ in 0..seconds {
            self.tick(ContextSample::on(&self.clock, Foreground::Other));
        }
    }

    fn away_for_minutes(&mut self, minutes: u64) {
        self.away_for_seconds(minutes * 60);
    }

    fn self_window_for_seconds(&mut self, seconds: u64) {
        for _ in 0..seconds {
            self.tick(ContextSample::on(&self.clock, Foreground::SelfWindow));
        }
    }

    /// An unreadable foreground for `seconds`.
    fn unknown_for_seconds(&mut self, seconds: u64) {
        for _ in 0..seconds {
            self.tick(ContextSample::on(&self.clock, Foreground::Unknown));
        }
    }

    /// A study sample flagged fullscreen for `seconds`: the DND case.
    fn fullscreen_for_seconds(&mut self, seconds: u64) {
        for _ in 0..seconds {
            self.tick(ContextSample::studying(&self.clock, StudyApp::VsCode).with_fullscreen(true));
        }
    }

    /// Study in a *different* whitelisted application for `seconds`.
    fn study_other_app_for_seconds(&mut self, app: StudyApp, seconds: u64) {
        for _ in 0..seconds {
            self.tick(ContextSample::studying(&self.clock, app));
        }
    }

    /// One sample in a study application whose last input was `idle_ms` ago.
    fn idle_for_seconds(&mut self, seconds: u64, idle_ms: u64) {
        for _ in 0..seconds {
            self.tick(ContextSample::studying(&self.clock, StudyApp::VsCode).with_idle_ms(idle_ms));
        }
    }

    /// Skip `seconds` of wall clock without a sample, then deliver one.
    fn jump_seconds(&mut self, seconds: u64) {
        self.at_ms = self.at_ms.saturating_add(seconds * 1_000);
        let sample = ContextSample {
            at_ms: self.at_ms,
            ..ContextSample::studying(&self.clock, StudyApp::VsCode)
        };
        let verdict = self.classifier.observe(&sample);
        if let Some(cue) = self.tracker.observe(TrackerInput::from_verdict(&verdict)) {
            self.report_cue(cue);
        }
        self.report_state_change();
    }

    fn command(&mut self, name: &str, command: TrackerCommand) {
        if let Some(cue) = self.tracker.command(command, self.at_ms) {
            self.report_cue(cue);
        }
        self.report_state_change();
        println!(
            "{{\"event\":\"command\",\"atMs\":{},\"command\":\"{}\",\"state\":\"{}\"}}",
            self.at_ms,
            name,
            self.tracker.state().as_str()
        );
    }

    /// Print the state unconditionally, even if it did not change.
    fn milestone(&mut self, label: &str) {
        let snapshot = self.tracker.snapshot();
        println!(
            "{{\"event\":\"milestone\",\"label\":\"{}\",\"atMs\":{},\"state\":\"{}\",\"round\":{},\"focusMs\":{},\"focusTargetMs\":{},\"nextReminderAtMs\":{},\"breakRemainingMs\":{},\"pauseReason\":{},\"reminders\":{},\"finished\":{}}}",
            label,
            self.at_ms,
            snapshot.state.as_str(),
            json_option_string(snapshot.round_id.as_deref()),
            snapshot.focus_elapsed_ms,
            snapshot.focus_target_ms,
            json_option_u64(snapshot.next_reminder_at_focus_ms),
            json_option_u64(snapshot.break_remaining_ms),
            json_option_string(snapshot.pause_reason.map(PauseReason::as_str)),
            self.reminders,
            self.finishes
        );
        self.printed_state = Some((
            snapshot.state,
            snapshot.round_id.clone(),
            snapshot.pause_reason,
        ));
    }

    fn report_cue(&mut self, cue: TimerCue) {
        match &cue {
            TimerCue::BreakDue {
                round_id,
                reminder_id,
                focus_elapsed_ms,
                ..
            } => {
                self.reminders += 1;
                println!(
                    "{{\"event\":\"reminder\",\"atMs\":{},\"round\":\"{}\",\"id\":\"{}\",\"focusMs\":{},\"index\":{}}}",
                    self.at_ms, round_id, reminder_id, focus_elapsed_ms, self.reminders
                );
            }
            TimerCue::BreakFinished {
                round_id,
                reminder_id,
                break_elapsed_ms,
            } => {
                self.finishes += 1;
                println!(
                    "{{\"event\":\"break_finished\",\"atMs\":{},\"round\":\"{}\",\"id\":\"{}\",\"breakMs\":{}}}",
                    self.at_ms, round_id, reminder_id, break_elapsed_ms
                );
            }
        }
    }

    /// Print only when the state, the round or the pause reason changed.
    fn report_state_change(&mut self) {
        let snapshot = self.tracker.snapshot();
        let key = (
            snapshot.state,
            snapshot.round_id.clone(),
            snapshot.pause_reason,
        );
        if self.printed_state.as_ref() == Some(&key) {
            return;
        }
        self.printed_state = Some(key);
        println!(
            "{{\"event\":\"state\",\"atMs\":{},\"state\":\"{}\",\"round\":{},\"pauseReason\":{},\"focusMs\":{}}}",
            self.at_ms,
            snapshot.state.as_str(),
            json_option_string(snapshot.round_id.as_deref()),
            json_option_string(snapshot.pause_reason.map(PauseReason::as_str)),
            snapshot.focus_elapsed_ms
        );
    }

    // ---- restart gate -------------------------------------------------

    /// One sample, printing a line whenever the restart gate, the foreground
    /// stability or the timer state changes.
    ///
    /// The gate timeline prints transitions only: a manual finish followed by
    /// thirty minutes of the same IDE is thirty minutes of "nothing happened",
    /// and what a reader needs to see is the two or three moments where
    /// something did.
    fn gate_tick(&mut self, sample: ContextSample) {
        self.at_ms += 1_000;
        let sample = ContextSample {
            at_ms: self.at_ms,
            ..sample
        };
        let verdict = self.classifier.observe(&sample);
        if let Some(cue) = self.tracker.observe(TrackerInput::from_verdict(&verdict)) {
            self.report_cue(cue);
        }

        let snapshot = self.tracker.snapshot();
        let key = (
            snapshot.restart_gate,
            verdict.foreground_stability,
            snapshot.state,
            snapshot.round_id.clone(),
        );
        if self.printed_gate.as_ref() == Some(&key) {
            return;
        }
        self.printed_gate = Some(key);
        println!(
            "{{\"event\":\"gate\",\"atMs\":{},\"wall\":\"{}\",\"scene\":\"{}\",\"reason\":\"{}\",\"stability\":\"{}\",\"gate\":\"{}\",\"state\":\"{}\",\"round\":{},\"focusMs\":{},\"sessions\":{},\"breaks\":{}}}",
            self.at_ms,
            clock_label(self.at_ms),
            verdict.scene.as_str(),
            verdict.reason.as_str(),
            verdict.foreground_stability.as_str(),
            snapshot.restart_gate.as_str(),
            snapshot.state.as_str(),
            json_option_string(snapshot.round_id.as_deref()),
            snapshot.focus_elapsed_ms,
            snapshot.completed_sessions,
            snapshot.completed_breaks
        );
    }

    fn gate_study_seconds(&mut self, seconds: u64) {
        for _ in 0..seconds {
            self.gate_tick(ContextSample::studying(&self.clock, StudyApp::VsCode));
        }
    }

    fn gate_other_app_seconds(&mut self, app: StudyApp, seconds: u64) {
        for _ in 0..seconds {
            self.gate_tick(ContextSample::studying(&self.clock, app));
        }
    }

    fn gate_away_seconds(&mut self, seconds: u64) {
        for _ in 0..seconds {
            self.gate_tick(ContextSample::on(&self.clock, Foreground::Other));
        }
    }

    fn gate_self_window_seconds(&mut self, seconds: u64) {
        for _ in 0..seconds {
            self.gate_tick(ContextSample::on(&self.clock, Foreground::SelfWindow));
        }
    }

    fn gate_unknown_seconds(&mut self, seconds: u64) {
        for _ in 0..seconds {
            self.gate_tick(ContextSample::on(&self.clock, Foreground::Unknown));
        }
    }

    fn gate_fullscreen_seconds(&mut self, seconds: u64) {
        for _ in 0..seconds {
            self.gate_tick(ContextSample::studying(&self.clock, StudyApp::VsCode).with_fullscreen(true));
        }
    }

    fn gate_command(&mut self, name: &str, command: TrackerCommand) {
        if let Some(cue) = self.tracker.command(command, self.at_ms) {
            self.report_cue(cue);
        }
        let snapshot = self.tracker.snapshot();
        println!(
            "{{\"event\":\"gate_command\",\"atMs\":{},\"wall\":\"{}\",\"command\":\"{}\",\"gate\":\"{}\",\"state\":\"{}\",\"round\":{},\"sessions\":{},\"breaks\":{}}}",
            self.at_ms,
            clock_label(self.at_ms),
            name,
            snapshot.restart_gate.as_str(),
            snapshot.state.as_str(),
            json_option_string(snapshot.round_id.as_deref()),
            snapshot.completed_sessions,
            snapshot.completed_breaks
        );
        self.printed_gate = None;
    }

    /// Print unconditionally, as a labelled reference point.
    fn gate_milestone(&mut self, label: &str) {
        let snapshot = self.tracker.snapshot();
        println!(
            "{{\"event\":\"gate_milestone\",\"label\":\"{}\",\"atMs\":{},\"wall\":\"{}\",\"gate\":\"{}\",\"state\":\"{}\",\"round\":{},\"focusMs\":{},\"sessions\":{},\"breaks\":{}}}",
            label,
            self.at_ms,
            clock_label(self.at_ms),
            snapshot.restart_gate.as_str(),
            snapshot.state.as_str(),
            json_option_string(snapshot.round_id.as_deref()),
            snapshot.focus_elapsed_ms,
            snapshot.completed_sessions,
            snapshot.completed_breaks
        );
    }

    /// The final line of every run, so a caller can assert on the totals
    /// without replaying the whole timeline.
    fn summary(&self) {
        let snapshot = self.tracker.snapshot();
        println!(
            "{{\"event\":\"summary\",\"atMs\":{},\"state\":\"{}\",\"round\":{},\"focusMs\":{},\"reminders\":{},\"finished\":{},\"wallSeconds\":{},\"gate\":\"{}\",\"sessions\":{},\"breaks\":{}}}",
            self.at_ms,
            snapshot.state.as_str(),
            json_option_string(snapshot.round_id.as_deref()),
            snapshot.focus_elapsed_ms,
            self.reminders,
            self.finishes,
            self.at_ms / 1_000,
            snapshot.restart_gate.as_str(),
            snapshot.completed_sessions,
            snapshot.completed_breaks
        );
    }
}

fn json_option_string(value: Option<&str>) -> String {
    match value {
        Some(text) => format!("\"{text}\""),
        None => "null".to_string(),
    }
}

/// Elapsed time as `MM:SS`, measured from the start of the run.
///
/// Every timeline starts one second before its origin, so the first sample is
/// at `-00:01`; reporting wall clock keeps a reader oriented through a script
/// that skips thirty minutes in a single line.
fn clock_label(at_ms: u64) -> String {
    let origin = 1_000_000u64.saturating_sub(1_000);
    let elapsed = at_ms.saturating_sub(origin);
    format!("{:02}:{:02}", elapsed / 60_000, (elapsed / 1_000) % 60)
}

fn json_option_u64(value: Option<u64>) -> String {
    match value {
        Some(number) => number.to_string(),
        None => "null".to_string(),
    }
}

/// Replay a restart-gate scenario through the real classifier and the real
/// tracker, printing only the moments where something changed.
///
/// The point of these scenarios is to watch the two facts the gate is built on
/// arrive and be ignored in the right order:
///
/// * `manual-finish` — finish by hand, then stay in the IDE for thirty minutes.
///   The gate must never open.
/// * `stable-other` — finish, leave for a browser for a minute. Only the
///   `stable_other` transition matters; nothing else happens.
/// * `quick-return` — finish, nine seconds away, straight back. Nine seconds was
///   never a departure, so the round stays stopped.
/// * `stable-return` — finish, a real departure, and a return that opens round 2.
/// * `self-window` — finish, then twenty seconds on the pet and forty. Neither
///   is a departure.
/// * `unknown` — finish, then an unreadable foreground for a minute.
/// * `fullscreen` — finish, then a fullscreen study window.
/// * `manual-start` — finish, then an explicit start while still in the IDE.
fn restart_gate_timeline(scenario: &str) -> bool {
    let mut t = TrackTimeline::new();

    match scenario {
        "manual-finish" => {
            t.gate_study_seconds(60);
            t.gate_milestone("one minute of study");
            t.gate_command("finish", TrackerCommand::FinishRound);
            t.gate_milestone("just after finishing");
            // Thirty minutes in the same IDE, one sample per second. Only the
            // opening transition prints: nothing else changes.
            t.gate_study_seconds(30 * 60);
            t.gate_milestone("30 minutes later, same IDE");
        }
        "stable-other" => {
            t.gate_study_seconds(60);
            t.gate_command("finish", TrackerCommand::FinishRound);
            // Ten seconds to become `stable_other`, then a minute of nothing.
            t.gate_away_seconds(60);
            t.gate_milestone("one minute in a browser");
        }
        "quick-return" => {
            t.gate_study_seconds(60);
            t.gate_command("finish", TrackerCommand::FinishRound);
            // Nine seconds away: still `candidate_other` for all of it.
            t.gate_away_seconds(9);
            t.gate_milestone("nine seconds away");
            t.gate_study_seconds(5);
            t.gate_milestone("back in the IDE");
        }
        "stable-return" => {
            t.gate_study_seconds(60);
            t.gate_command("finish", TrackerCommand::FinishRound);
            t.gate_away_seconds(30);
            t.gate_milestone("thirty seconds away");
            // Ten seconds of `candidate_study` before the return is confirmed.
            t.gate_study_seconds(10);
            t.gate_milestone("back in the IDE, still debouncing");
            t.gate_study_seconds(1);
            t.gate_milestone("back in the IDE, round 2");
        }
        "self-window" => {
            t.gate_study_seconds(60);
            t.gate_command("finish", TrackerCommand::FinishRound);
            t.gate_self_window_seconds(20);
            t.gate_milestone("20 s on the pet (inside the tolerance)");
            t.gate_self_window_seconds(20);
            t.gate_milestone("40 s on the pet (past the tolerance)");
            t.gate_study_seconds(15);
            t.gate_milestone("back in the IDE");
        }
        "unknown" => {
            t.gate_study_seconds(60);
            t.gate_command("finish", TrackerCommand::FinishRound);
            t.gate_unknown_seconds(60);
            t.gate_milestone("a minute of unreadable foreground");
            t.gate_study_seconds(15);
            t.gate_milestone("back in the IDE");
        }
        "fullscreen" => {
            t.gate_study_seconds(60);
            t.gate_command("finish", TrackerCommand::FinishRound);
            t.gate_fullscreen_seconds(60);
            t.gate_milestone("a minute of fullscreen");
            t.gate_study_seconds(15);
            t.gate_milestone("back in the IDE");
        }
        "manual-start" => {
            t.gate_study_seconds(60);
            t.gate_command("finish", TrackerCommand::FinishRound);
            // Still in the IDE, still stopped. An explicit start is the one
            // thing that opens a round without a departure.
            t.gate_study_seconds(30);
            t.gate_command("start", TrackerCommand::StartRound);
            t.gate_milestone("after an explicit start");
            t.gate_study_seconds(5);
            t.gate_milestone("five seconds into round 2");
        }
        // A whitelist switch: two study applications trading the foreground is
        // not a departure, however long it goes on.
        "app-switch" => {
            t.gate_study_seconds(60);
            t.gate_command("finish", TrackerCommand::FinishRound);
            for _ in 0..3 {
                t.gate_other_app_seconds(StudyApp::Clion, 30);
                t.gate_other_app_seconds(StudyApp::VsCode, 30);
            }
            t.gate_milestone("three minutes of switching between IDEs");
        }
        _ => return false,
    }

    t.summary();
    true
}

/// Drives the real [`SceneClassifier`] over a scripted timeline.
///
/// The scenes here are the boundaries the Day 2 acceptance calls out, replayed on
/// a mock clock so they finish in milliseconds instead of in real minutes.
fn scene_timeline(scenario: &str) -> bool {
    let mut script = Script::new();
    match scenario {
        // One sample per second from a study application. Idle at 8 s, Study at
        // 10 s: the debounce boundary the acceptance calls out.
        "debounce" => script.stable_study(10),
        // Stable study, a whitelist switch (no new debounce, and the switching
        // sample credits nothing), a non-whitelist app (immediate loss of
        // qualification), then a return that has to earn its ten seconds again.
        "switch" => {
            script.stable_study(10);
            script.study(11, StudyApp::Clion);
            script.study(12, StudyApp::Clion);
            script.other(13);
            for second in 14..=25u64 {
                script.study(second, StudyApp::Clion);
            }
        }
        // Stable study, then our own window for 32 s: the tolerance holds the
        // context for exactly 30 s, then expires and the streak is dropped.
        "self-window" => {
            script.stable_study(10);
            for second in 11..=42u64 {
                script.self_window(second);
            }
            for second in 43..=53u64 {
                script.study(second, StudyApp::VsCode);
            }
        }
        // The 299 s / 300 s boundary on either side, then the return.
        "idle" => {
            script.stable_study(10);
            script.idle(11, StudyApp::VsCode, 299_000);
            script.idle(12, StudyApp::VsCode, 300_000);
            script.idle(13, StudyApp::VsCode, 301_000);
            for second in 14..=24u64 {
                script.idle(second, StudyApp::VsCode, 0);
            }
        }
        // Fullscreen entry, then the quiet samples needed to clear the DND.
        "fullscreen" => {
            script.stable_study(10);
            script.fullscreen(11, StudyApp::VsCode);
            for second in 12..=23u64 {
                script.study(second, StudyApp::VsCode);
            }
        }
        // Unknown foreground, an unreadable idle counter, then a ten minute
        // hole in the sampling, then the cadence resumes.
        "anomaly" => {
            script.stable_study(10);
            script.unknown(11);
            script.at(12, |clock| {
                ContextSample::studying(clock, StudyApp::VsCode).with_idle_unknown(0)
            });
            for second in 612..=623u64 {
                script.study(second, StudyApp::VsCode);
            }
        }
        // Priority: a lock while fullscreen, with the user away for minutes.
        // Lock and idle both outrank everything; the unlock then still needs a
        // fresh sample before any scene may be reported again.
        "priority" => {
            script.stable_study(10);
            script.event(SessionEvent::Lock);
            let crowded = |clock: &MockClock| {
                ContextSample::studying(clock, StudyApp::VsCode)
                    .with_fullscreen(true)
                    .with_idle_ms(400_000)
            };
            script.at(11, crowded);
            script.at(12, crowded);
            // Unlocked at the instant of the next sample.
            script.event(SessionEvent::Unlock);
            script.at(12, crowded);
            script.study(13, StudyApp::VsCode);
        }
        _ => return false,
    }
    script.replay()
}

fn print_verdict(verdict: &SceneVerdict) {
    let (self_state, held) = match verdict.self_window {
        SelfWindowState::NotSelf => ("not_self", None),
        SelfWindowState::WithinGrace { held_ms } => ("within_grace", Some(held_ms)),
        SelfWindowState::BeyondGrace { held_ms } => ("beyond_grace", Some(held_ms)),
    };
    println!(
        "{{\"atMs\":{},\"scene\":\"{}\",\"reason\":\"{}\",\"stable\":{},\"studyAllowed\":{},\"accruableMs\":{},\"studyApp\":{},\"selfWindow\":\"{}\",\"heldMs\":{}}}",
        verdict.at_ms,
        verdict.scene.as_str(),
        reason_name(verdict.reason),
        verdict.stable,
        verdict.study_allowed,
        verdict.accruable_ms(),
        json_string(verdict.study_app.map(|app| app.id())),
        self_state,
        match held {
            Some(ms) => ms.to_string(),
            None => "null".to_string(),
        }
    );
}

fn reason_name(reason: SceneReason) -> &'static str {
    match reason {
        SceneReason::NoQualifyingWindow => "no_qualifying_window",
        SceneReason::StableStudyApp => "stable_study_app",
        SceneReason::StudyAppSwitched => "study_app_switched",
        SceneReason::SelfWindowRetained => "self_window_retained",
        SceneReason::SelfWindowExpired => "self_window_expired",
        SceneReason::IdleThreshold => "idle_threshold",
        SceneReason::Fullscreen => "fullscreen",
        SceneReason::FullscreenSettling => "fullscreen_settling",
        SceneReason::SessionInactive => "session_inactive",
        SceneReason::SensorUnavailable => "sensor_unavailable",
        SceneReason::StaleSample => "stale_sample",
    }
}

#[allow(dead_code)]
fn scene_name(scene: Scene) -> &'static str {
    scene.as_str()
}

fn event_name(event: SessionEvent) -> &'static str {
    match event {
        SessionEvent::Lock => "lock",
        SessionEvent::Unlock => "unlock",
        SessionEvent::Suspend => "suspend",
        SessionEvent::Resume => "resume",
        SessionEvent::Disconnect => "disconnect",
        SessionEvent::Connect => "connect",
    }
}
