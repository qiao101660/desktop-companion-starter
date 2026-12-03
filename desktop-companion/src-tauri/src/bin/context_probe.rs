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
//!
//! Output is JSON per line so a result can be pasted into a report without
//! further parsing. Only the executable basename of the foreground window
//! appears; no window title, path or content is read.

use desktop_companion_lib::context::{
    ensure_dpi_aware, process_basename, ContextSample, ContextSource, Foreground, GreetingGate,
    MockClock, SelfWindowGrace, SelfWindowState, SessionState, StudyApp, WindowsContextSource,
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

    if has("--grace-timeline") {
        let grace = value("--grace")
            .and_then(|raw| raw.parse::<u64>().ok())
            .unwrap_or(30);
        grace_timeline(grace);
        return;
    }

    let mut source = WindowsContextSource::with_system_clock();
    loop {
        let sample = source.sample();
        println!(
            "{{\"atMs\":{},\"day\":\"{}\",\"foreground\":{},\"idleMs\":{},\"fullscreen\":{},\"session\":\"{}\"}}",
            sample.at_ms,
            sample.local_day,
            describe(sample.foreground, sample.exe.as_deref()),
            sample.idle_ms,
            sample.fullscreen,
            session_name(sample.session)
        );

        if has("--once") {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(1000));
    }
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
