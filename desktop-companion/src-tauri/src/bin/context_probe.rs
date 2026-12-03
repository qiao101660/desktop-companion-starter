//! Foreground sensor probe.
//!
//! Two modes:
//!
//! * `context_probe` — print one reading per second, so the window in front can
//!   be switched by hand and the recognition observed live.
//! * `context_probe --once` — a single reading, for scripting a sweep over the
//!   installed applications.
//!
//! Output is JSON per line so a result can be pasted into a report without
//! further parsing. Only the executable basename of the foreground window
//! appears; no window title, path or content is read.

use desktop_companion_lib::context::{
    process_basename, ContextSource, Foreground, SessionState, StudyApp, WindowsContextSource,
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.iter().any(|arg| arg == "--whitelist") {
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

    // Reports how this very process is classified. Running the probe under each
    // whitelisted file name exercises the real image-name path end to end
    // without needing to steal the foreground window.
    if args.iter().any(|arg| arg == "--self") {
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

    let once = args.iter().any(|arg| arg == "--once");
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

        if once {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(1000));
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
