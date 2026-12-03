//! Bring another process's window to the front.
//!
//! A background process is not normally allowed to call `SetForegroundWindow`.
//! Attaching to the input queue of the thread that currently owns the foreground
//! shares its input state, which makes the call legal — the same technique
//! launchers and accessibility tools use.
//!
//! This exists so the live foreground path can be exercised against a real
//! application. It is a test utility, not part of the shipped sensor.
//!
//! Usage: `focus_window --pid N [--sample] [--settle MS] [--hold MS]` → JSON on
//! one line.
//!
//! `--sample` reads the foreground through the production classifier inside
//! this same process, *after* the focus has settled. Sampling from a second
//! process would be useless: this process owns the input queue while it lives,
//! and Windows hands the foreground back to the previous window the moment it
//! exits. The reading has to be taken while the focus is still ours.
//!
//! `--hold MS` keeps this process alive for that long, which is what lets a
//! *separate* probe read the same foreground while it lasts. Without it the
//! focus is gone before another binary can start.
//!
//! `--self-pid P` classifies as if process `P` were the companion, so the
//! self-window rule can be exercised against the real application's window
//! without adding instrumentation to the application itself.

#![cfg(windows)]
#![allow(non_snake_case, non_camel_case_types)]


#[cfg(windows)]
fn main() {
    imp::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("focus_window is Windows only");
    std::process::exit(2);
}

#[cfg(windows)]
mod imp {
    use desktop_companion_lib::context::{Foreground, WindowsContextSource};

    type HWND = isize;

    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(
            callback: Option<unsafe extern "system" fn(HWND, isize) -> i32>,
            data: isize,
        ) -> i32;
        fn IsWindowVisible(hwnd: HWND) -> i32;
        fn GetWindowThreadProcessId(hwnd: HWND, pid: *mut u32) -> u32;
        fn GetWindowTextLengthW(hwnd: HWND) -> i32;
        fn GetWindow(hwnd: HWND, command: u32) -> HWND;
        fn SetForegroundWindow(hwnd: HWND) -> i32;
        fn GetForegroundWindow() -> HWND;
        fn AttachThreadInput(attach: u32, to: u32, do_attach: i32) -> i32;
        fn ShowWindow(hwnd: HWND, command: i32) -> i32;
        fn IsIconic(hwnd: HWND) -> i32;
        fn BringWindowToTop(hwnd: HWND) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThreadId() -> u32;
    }

    const GW_OWNER: u32 = 4;
    const SW_RESTORE: i32 = 9;

    /// Collect a top-level, visible, titled window owned by the target process.
    unsafe extern "system" fn collect(hwnd: HWND, data: isize) -> i32 {
        let state = unsafe { &mut *(data as *mut (u32, Vec<HWND>)) };
        let target = state.0;
        let list = &mut state.1;

        if unsafe { IsWindowVisible(hwnd) } == 0 {
            return 1;
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid != target {
            return 1;
        }
        // A visible title is the cheapest proxy for "a window the user could be
        // looking at"; owned popups and tool windows have none.
        if unsafe { GetWindowTextLengthW(hwnd) } == 0 {
            return 1;
        }
        if unsafe { GetWindow(hwnd, GW_OWNER) } != 0 {
            return 1;
        }
        list.push(hwnd);
        1
    }

    fn focus(pid: u32) -> Option<HWND> {
        let mut state: (u32, Vec<HWND>) = (pid, Vec::new());
        let data = (&mut state) as *mut (u32, Vec<HWND>) as isize;
        unsafe { EnumWindows(Some(collect), data) };

        let target = *state.1.first()?;

        if unsafe { IsIconic(target) } != 0 {
            unsafe { ShowWindow(target, SW_RESTORE) };
        }

        let foreground = unsafe { GetForegroundWindow() };
        let foreground_thread = if foreground != 0 {
            unsafe { GetWindowThreadProcessId(foreground, std::ptr::null_mut()) }
        } else {
            0
        };
        let own_thread = unsafe { GetCurrentThreadId() };

        let attached = foreground_thread != 0
            && foreground_thread != own_thread
            && unsafe { AttachThreadInput(own_thread, foreground_thread, 1) } != 0;

        unsafe { BringWindowToTop(target) };
        unsafe { SetForegroundWindow(target) };

        if attached {
            unsafe { AttachThreadInput(own_thread, foreground_thread, 0) };
        }

        // SetForegroundWindow returns non-zero even when the OS merely flashes
        // the taskbar button, so trust the actual foreground window instead.
        if unsafe { GetForegroundWindow() } == target {
            Some(target)
        } else {
            None
        }
    }

    pub fn run() {
        // Same as the shipped sensor: DPI awareness must be established before
        // any geometry is measured, or a scaled monitor reports a different
        // coordinate space than the window frame.
        desktop_companion_lib::context::ensure_dpi_aware();

        let args: Vec<String> = std::env::args().skip(1).collect();
        let value = |flag: &str| -> Option<String> {
            let index = args.iter().position(|arg| arg == flag)?;
            args.get(index + 1).cloned()
        };

        let Some(pid) = value("--pid").and_then(|value| value.parse::<u32>().ok()) else {
            eprintln!("usage: focus_window --pid N [--sample] [--settle MS]");
            std::process::exit(2);
        };
        let sample = args.iter().any(|arg| arg == "--sample");
        let settle_ms = value("--settle")
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(400);
        let hold_ms = value("--hold")
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0);
        // Default: our own pid, i.e. "a stranger is in front". Passing the
        // target's pid asks the production rule the opposite question — "is this
        // my own window?" — against a real window of a real process.
        let self_pid = value("--self-pid")
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or_else(std::process::id);

        let focused = focus(pid);

        if focused.is_none() {
            println!(
                "{{\"requestedPid\":{},\"focused\":false,\"hwnd\":0,\"foregroundNow\":{}}}",
                pid,
                unsafe { GetForegroundWindow() }
            );
            // Non-zero exit when the window did not come to the front, so a
            // caller cannot mistake a flash for a success.
            std::process::exit(1);
        }
        let target = focused.unwrap_or(0);

        if !sample {
            println!(
                "{{\"requestedPid\":{},\"focused\":true,\"hwnd\":{},\"foregroundNow\":{}}}",
                pid,
                target,
                unsafe { GetForegroundWindow() }
            );
            return;
        }

        // Let the target finish activating before asking the sensor what is in
        // front, otherwise the sample can race the window manager.
        std::thread::sleep(std::time::Duration::from_millis(settle_ms));

        // Re-check ownership: focus that silently drifted back would otherwise
        // be reported as a success for the wrong window.
        let still_ours = unsafe { GetForegroundWindow() } == target;
        // `self_pid` decides the answer: our own pid asks "is a stranger in
        // front?", the target's pid asks "is this my own window?".
        let reading = WindowsContextSource::read_foreground(self_pid);
        let (kind, id, name) = match reading.foreground {
            Foreground::Study(app) => ("study", app.id().to_string(), app.display_name().to_string()),
            Foreground::SelfWindow => ("self_window", String::new(), String::new()),
            Foreground::Other => ("other", String::new(), String::new()),
            Foreground::Unknown => ("unknown", String::new(), String::new()),
        };
        let exe = reading.exe.clone().unwrap_or_default();
        println!(
            "{{\"requestedPid\":{},\"selfPid\":{},\"focused\":true,\"hwnd\":{},\"stillForeground\":{},\"sampled\":{{\"kind\":\"{}\",\"id\":\"{}\",\"name\":\"{}\",\"exe\":\"{}\",\"fullscreen\":{}}}}}",
            pid, self_pid, target, still_ours, kind, id, name, exe, reading.fullscreen
        );

        if !still_ours {
            std::process::exit(1);
        }

        // Staying alive is what keeps the focus pinned: Windows restores the
        // previous foreground window when the thread that owns it exits, so a
        // second probe can only observe this window while we are still here.
        if hold_ms > 0 {
            std::thread::sleep(std::time::Duration::from_millis(hold_ms));
        }
    }
}
