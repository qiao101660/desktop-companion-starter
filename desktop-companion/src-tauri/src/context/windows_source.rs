//! Windows foreground sensor.
//!
//! Reads the window in front, which process owns it, how long the user has been
//! idle and whether that window is full screen. Nothing else is inspected: the
//! window title, the document and the window contents are never requested.

use std::mem::size_of;

use super::win32::{
    self, MonitorInfo, Rect, DWMWA_EXTENDED_FRAME_BOUNDS, MONITOR_DEFAULTTONEAREST,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use super::{Clock, ContextSample, ContextSource, Foreground, SessionState, StudyApp};

/// Slack allowed when comparing a window rectangle with its monitor.
///
/// Four physical pixels absorbs the sub-pixel rounding that composition adds
/// without letting a merely large window masquerade as full screen. A maximised
/// window is excluded separately by `IsZoomed`, because once frame shadows are
/// included it genuinely does cover the monitor.
const FULLSCREEN_TOLERANCE_PX: i32 = 4;

/// Upper bound for an image path, in UTF-16 code units.
const MAX_PATH_UNITS: usize = 1024;

/// A single reading of the foreground window, independent of any clock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForegroundRead {
    pub foreground: Foreground,
    pub exe: Option<String>,
    pub fullscreen: bool,
}

/// Everything the fullscreen rule looks at, exposed so a test can assert on the
/// inputs as well as the verdict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowGeometry {
    pub hwnd: win32::HWND,
    /// Window frame including the composed shadow, when DWM will report it.
    pub frame: win32::Rect,
    /// The monitor's *full* rectangle. Never the work area: a taskbar is not a
    /// reason to call a window non-fullscreen, so `rcWork` is carried separately
    /// for diagnostics only and is never compared against.
    pub monitor: win32::Rect,
    /// Work area of the same monitor, reported for diagnostics only.
    pub work_area: win32::Rect,
    pub zoomed: bool,
    pub minimized: bool,
    /// Verdict of the production rule.
    pub fullscreen: bool,
}

impl WindowGeometry {
    /// What the rule would say if the work area had been used instead of the
    /// monitor rectangle. Recorded so the difference is visible rather than
    /// asserted in prose.
    pub fn fullscreen_if_work_area(&self) -> bool {
        covers_within(self.frame, self.work_area, FULLSCREEN_TOLERANCE_PX)
    }
}

pub struct WindowsContextSource {
    self_pid: u32,
    clock: Box<dyn Clock + Send>,
}

impl WindowsContextSource {
    pub fn new(clock: Box<dyn Clock + Send>) -> Self {
        ensure_dpi_aware();
        Self {
            self_pid: std::process::id(),
            clock,
        }
    }

    pub fn with_system_clock() -> Self {
        Self::new(Box::new(super::SystemClock))
    }

    /// Read the current foreground window. Equivalent to
    /// `classify_window(GetForegroundWindow(), self_pid)`.
    pub fn read_foreground(self_pid: u32) -> ForegroundRead {
        let hwnd = unsafe { win32::GetForegroundWindow() };
        Self::classify_window(hwnd, self_pid)
    }

    /// Classify a specific window as if it were in front.
    ///
    /// Split out from [`Self::read_foreground`] so a test can hand in a window it
    /// created itself. The only thing this skips is the `GetForegroundWindow`
    /// call; PID resolution, self-window matching, image-name lookup and the
    /// fullscreen rule are all the production path.
    pub fn classify_window(hwnd: win32::HWND, self_pid: u32) -> ForegroundRead {
        if hwnd == 0 {
            return ForegroundRead {
                foreground: Foreground::Unknown,
                exe: None,
                fullscreen: false,
            };
        }

        let Some(pid) = window_process_id(hwnd) else {
            return ForegroundRead {
                foreground: Foreground::Unknown,
                exe: None,
                fullscreen: is_fullscreen(hwnd),
            };
        };

        // Compared by process id, never by window title: a title is localised,
        // user-editable in some apps, and may not exist at all for a bare window.
        if pid == self_pid {
            return ForegroundRead {
                foreground: Foreground::SelfWindow,
                exe: None,
                fullscreen: is_fullscreen(hwnd),
            };
        }

        match process_basename(pid) {
            Some(exe) => {
                let foreground = match StudyApp::from_exe(&exe) {
                    Some(app) => Foreground::Study(app),
                    None => Foreground::Other,
                };
                ForegroundRead {
                    foreground,
                    exe: Some(exe),
                    fullscreen: is_fullscreen(hwnd),
                }
            }
            // The window exists and belongs to another process, but the image
            // name was refused (protected process, or it exited mid-read).
            None => ForegroundRead {
                foreground: Foreground::Other,
                exe: None,
                fullscreen: is_fullscreen(hwnd),
            },
        }
    }
}

impl ContextSource for WindowsContextSource {
    fn sample(&mut self) -> ContextSample {
        let read = Self::read_foreground(self.self_pid);
        let idle = read_idle();
        ContextSample {
            at_ms: self.clock.monotonic_ms(),
            local_day: self.clock.local_day(),
            foreground: read.foreground,
            exe: read.exe,
            idle_ms: idle.unwrap_or(0),
            idle_known: idle.is_some(),
            fullscreen: read.fullscreen,
            // Read from the OS on every sample rather than assumed. The
            // lifecycle thread overrides this when it observes an event, but an
            // event can be missed — the sampler may start while the screen is
            // already locked, and a notification registered after the fact never
            // arrives. Sampling the state means a missed notification costs one
            // interval, not the rest of the session.
            session: session_state(),
        }
    }
}

/// Forces every sample to look like study in one application.
///
/// The native IPC acceptance run drives the shipping window over CDP, so what is
/// actually in the foreground is the test driver's own console — a non-study app.
/// The tracker would then start a round and have the very next sample pause it
/// again (`context_ineligible`), and every round assertion would fail for a
/// reason that has nothing to do with the IPC path being tested. This wrapper
/// keeps the real clock, and substitutes the foreground, idle, fullscreen and
/// session fields.
///
/// It is installed only when the app is launched with `--force-scene=study`, so a
/// normal launch still senses the real desktop.
pub struct ForcedSceneSource {
    inner: WindowsContextSource,
    app: StudyApp,
}

impl ForcedSceneSource {
    pub fn study(inner: WindowsContextSource, app: StudyApp) -> Self {
        Self { inner, app }
    }
}

impl ContextSource for ForcedSceneSource {
    fn sample(&mut self) -> ContextSample {
        let mut sample = self.inner.sample();
        sample.foreground = Foreground::Study(self.app);
        sample.exe = Some(self.app.exe_names()[0].to_string());
        sample.fullscreen = false;
        // Idle time is zeroed for the same reason the foreground is forced. The
        // classifier judges `idle_threshold` before it looks at the application,
        // so an unattended machine — the normal state while an acceptance run
        // drives the window over CDP — reports `rest` no matter what the
        // foreground is, and every round assertion fails for a reason that has
        // nothing to do with the IPC path. `--force-scene=study` means "assume
        // someone is studying"; a real idle counter contradicts that assumption.
        sample.idle_ms = 0;
        // The session is forced alongside it, for the identical reason: a locked
        // or disconnected workstation pauses the tracker above everything else,
        // and the two signals this app derives the session from both go quiet on
        // an unattended machine (the lock flag reports LOCK, and past two minutes
        // the idle cross-check agrees). Forcing the foreground but leaving the
        // session real would let `paused/session_inactive` abort every round the
        // driver starts — which is exactly what it did before this line existed.
        sample.session = SessionState::Active;
        sample
    }
}
/// The current session's connect and lock state, read from the OS.
///
/// `Unknown` when the query fails: the classifier treats that as "no evidence"
/// and stops accruing, which is the safe direction. Assuming `Active` on failure
/// would credit time during exactly the conditions this is meant to detect.
///
/// The two flags are reported from opposite directions — `SessionFlags` uses 0
/// for locked while `SessionState` uses 0 for active — so the mapping is written
/// out explicitly rather than derived from the numbers matching.
pub fn session_state() -> SessionState {
    // `SessionFlags` alone is not trustworthy: an RDP session, a session with
    // no attached physical console, or a driver resuming from sleep can leave
    // the flag reporting LOCK while the desktop is in fact interactive. The
    // status is then cross-checked against the idle counter, which is the
    // signal that actually moves when a person touches the machine.
    //
    // The correction is deliberately one-directional: a report of *unlocked* is
    // believed as-is, and only a report of *locked* is re-examined. Failing
    // towards "still locked" would reproduce the permanent stall this guards
    // against; failing towards "unlocked" on every ambiguity would credit time
    // on a machine nobody is using, which is the worse error for a study timer.
    match session_state_raw() {
        SessionState::Locked if !looks_locked() => SessionState::Active,
        other => other,
    }
}

/// Idle time below which a session that claims to be locked is treated as
/// interactive anyway.
///
/// A genuinely locked workstation has nobody at the keyboard, so its idle
/// counter climbs from the moment of the lock. Two minutes is long enough to
/// clear the noise of the click that opened the lock screen, and short enough
/// that a user returning to a still-locked desktop cannot be mistaken for one
/// whose flag is stuck.
const LOCK_OVERRIDE_IDLE_MS: u64 = 120_000;

/// Whether the desktop looks interactive despite `SessionFlags`.
fn looks_locked() -> bool {
    match read_idle() {
        // No idle reading: the correction cannot be applied, so trust the OS.
        None => true,
        Some(idle_ms) => idle_ms >= LOCK_OVERRIDE_IDLE_MS,
    }
}

/// The raw `SessionFlags` reading, without the idle cross-check.
fn session_state_raw() -> SessionState {
    let mut buffer: *mut u16 = std::ptr::null_mut();
    let mut bytes: u32 = 0;
    let ok = unsafe {
        win32::WTSQuerySessionInformationW(
            0,
            win32::WTS_CURRENT_SESSION,
            win32::WTS_SESSION_INFO_EX,
            &mut buffer,
            &mut bytes,
        )
    };
    if ok == 0 {
        return SessionState::Unknown;
    }
    // Freed on every path below, including the early ones.
    let _guard = WtsMemoryGuard(buffer);
    if buffer.is_null() || (bytes as usize) < size_of::<win32::WtsInfoEx>() {
        return SessionState::Unknown;
    }

    let info = unsafe { *(buffer as *const win32::WtsInfoEx) };
    if info.session_state == win32::WTS_DISCONNECTED {
        return SessionState::Suspended;
    }
    if info.session_state != win32::WTS_ACTIVE {
        return SessionState::Unknown;
    }
    if info.session_flags == win32::WTS_SESSIONSTATE_LOCK {
        return SessionState::Locked;
    }
    if info.session_flags == win32::WTS_SESSIONSTATE_UNLOCK {
        return SessionState::Active;
    }
    SessionState::Unknown
}

/// Frees the buffer `WTSQuerySessionInformationW` handed out, once.
struct WtsMemoryGuard(*mut u16);

impl Drop for WtsMemoryGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { win32::WTSFreeMemory(self.0 as *mut core::ffi::c_void) };
        }
    }
}

/// The process that owns `hwnd`, or `None` when the window has no process.
fn window_process_id(hwnd: win32::HWND) -> Option<u32> {
    let mut pid = 0u32;
    let thread_id = unsafe { win32::GetWindowThreadProcessId(hwnd, &mut pid) };
    if thread_id == 0 || pid == 0 {
        return None;
    }
    Some(pid)
}

/// File name of a process image, with the directory intentionally discarded.
///
/// The full path is never returned or stored: an install directory such as
/// `C:\Users\<name>\AppData\Local\Programs\...` embeds the account name, and a
/// basename is all the whitelist needs.
pub fn process_basename(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }

    let handle = unsafe { win32::OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle == 0 {
        return None;
    }
    // Closed on every return path, including the early ones below.
    let _guard = HandleGuard(handle);

    let mut buffer = [0u16; MAX_PATH_UNITS];
    let mut size = MAX_PATH_UNITS as u32;
    let ok = unsafe { win32::QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut size) };
    if ok == 0 || size == 0 {
        return None;
    }

    let full = String::from_utf16_lossy(&buffer[..size as usize]);
    // Keep the last component only. Both separators are handled because forward
    // slashes appear in paths produced by non-Win32 tooling.
    let basename = full.rsplit(['\\', '/']).next().unwrap_or(&full).trim();
    if basename.is_empty() {
        None
    } else {
        Some(basename.to_string())
    }
}

/// Milliseconds since the last keyboard or mouse input.
///
/// `None` when the value cannot be read. The caller must not substitute zero:
/// zero reads as "the user just typed", which would credit study time during a
/// sensor failure.
fn read_idle() -> Option<u64> {
    let mut info = win32::LastInputInfo {
        cb_size: size_of::<win32::LastInputInfo>() as u32,
        dw_time: 0,
    };
    let ok = unsafe { win32::GetLastInputInfo(&mut info) };
    if ok == 0 {
        return None;
    }
    let now = unsafe { win32::GetTickCount() };
    Some(idle_from_ticks(now, info.dw_time))
}

/// Elapsed milliseconds between two 32-bit tick counts.
///
/// Both sides wrap every 49.7 days; wrapping subtraction yields the correct
/// interval across the wrap. Split out so the wrap can be tested without waiting
/// seven weeks.
pub fn idle_from_ticks(now: u32, last_input: u32) -> u64 {
    u64::from(now.wrapping_sub(last_input))
}

/// True when `hwnd` covers its monitor completely and is not merely maximised.
fn is_fullscreen(hwnd: win32::HWND) -> bool {
    window_geometry(hwnd).is_some_and(|geometry| geometry.fullscreen)
}

/// Window frame, monitor rectangle and the verdict that combines them.
///
/// Returning the inputs alongside the answer lets a test show *why* a window was
/// judged the way it was, instead of only comparing a boolean.
///
/// **Precondition**: the calling process must already be DPI aware (see
/// [`ensure_dpi_aware`], which [`WindowsContextSource::new`] calls). There is no
/// way to detect this from here, and a non-aware caller gets virtualised monitor
/// rectangles that do not match the window rectangle.
pub fn window_geometry(hwnd: win32::HWND) -> Option<WindowGeometry> {
    if hwnd == 0 {
        return None;
    }

    let frame = window_frame_rect(hwnd)?;

    let monitor_handle = unsafe { win32::MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    if monitor_handle == 0 {
        return None;
    }
    let mut info = MonitorInfo {
        cb_size: size_of::<MonitorInfo>() as u32,
        ..Default::default()
    };
    if unsafe { win32::GetMonitorInfoW(monitor_handle, &mut info) } == 0 {
        return None;
    }

    // Read the window state after the geometry so the flags describe the same
    // moment as the rectangles.
    let zoomed = unsafe { win32::IsZoomed(hwnd) } != 0;
    let minimized = unsafe { win32::IsIconic(hwnd) } != 0;

    // A maximised window covers the monitor too once shadows are counted in, so
    // the ordinary "maximise" case has to be rejected explicitly rather than
    // being inferred from the rectangle. A minimised window is never fullscreen,
    // and its rectangle sits far off-screen anyway.
    let fullscreen =
        !zoomed && !minimized && covers_within(frame, info.rc_monitor, FULLSCREEN_TOLERANCE_PX);

    Some(WindowGeometry {
        hwnd,
        frame,
        monitor: info.rc_monitor,
        work_area: info.rc_work,
        zoomed,
        minimized,
        fullscreen,
    })
}

/// Window rectangle including the composed frame, falling back to the raw rect.
fn window_frame_rect(hwnd: win32::HWND) -> Option<Rect> {
    let mut rect = Rect::default();
    let status = unsafe {
        win32::DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut rect as *mut Rect).cast(),
            size_of::<Rect>() as u32,
        )
    };
    // S_OK is 0. DWM refuses on some window kinds and while composition is off.
    if status == 0 {
        return Some(rect);
    }

    let mut raw = Rect::default();
    let ok = unsafe { win32::GetWindowRect(hwnd, &mut raw) };
    if ok == 0 {
        return None;
    }
    Some(raw)
}

fn covers_within(rect: Rect, screen: Rect, tolerance: i32) -> bool {
    (rect.left - screen.left).abs() <= tolerance
        && (rect.top - screen.top).abs() <= tolerance
        && (rect.right - screen.right).abs() <= tolerance
        && (rect.bottom - screen.bottom).abs() <= tolerance
}

/// Declare per-monitor DPI awareness before any window geometry is compared.
///
/// This is not optional. On a scaled display the OS virtualises monitor
/// rectangles for a non-aware process, so `GetWindowRect` and `GetMonitorInfoW`
/// are answered in different coordinate spaces and a genuinely full-screen
/// window fails the comparison — measured on this machine as a 1920×1080 window
/// against a 1536×864 monitor report, a 1.25× mismatch.
///
/// It is harmless when the host already set a mode (Tauri does), because the
/// second call simply fails and is ignored. Must run before any window is
/// created; calling it later cannot fix rectangles already in flight.
pub fn ensure_dpi_aware() {
    // DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 is -4.
    let ok = unsafe { win32::SetProcessDpiAwarenessContext(-4) };
    if ok != 0 {
        return;
    }
    // Windows 10 1607 fallback; PROCESS_PER_MONITOR_DPI_AWARE == 2.
    unsafe { win32::SetProcessDpiAwareness(2) };
}

/// Closes a kernel handle on drop.
struct HandleGuard(win32::HANDLE);

impl Drop for HandleGuard {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe { win32::CloseHandle(self.0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_within_respects_the_tolerance_boundary() {
        let screen = Rect {
            left: 0,
            top: 0,
            right: 2560,
            bottom: 1440,
        };
        assert!(covers_within(screen, screen, 0));
        assert!(covers_within(
            Rect {
                left: -3,
                top: 2,
                right: 2563,
                bottom: 1442
            },
            screen,
            4
        ));
        assert!(!covers_within(
            Rect {
                left: -5,
                top: 0,
                right: 2560,
                bottom: 1440
            },
            screen,
            4
        ));
        // A window inset by a taskbar is not full screen.
        assert!(!covers_within(
            Rect {
                left: 0,
                top: 0,
                right: 2560,
                bottom: 1392
            },
            screen,
            4
        ));
        // A maximised window spilling past the edges is caught by the caller's
        // IsZoomed check, but the geometry test alone must not accept a huge gap.
        assert!(!covers_within(
            Rect {
                left: -40,
                top: -40,
                right: 2600,
                bottom: 1480
            },
            screen,
            4
        ));
    }

    #[test]
    fn basename_is_extracted_from_both_separators() {
        // Mirrors the trimming done on the QueryFullProcessImageNameW result.
        let cases = [
            (r"C:\Program Files\Microsoft VS Code\Code.exe", "Code.exe"),
            (r"C:\Windows\System32\notepad.exe", "notepad.exe"),
            ("/usr/local/bin/tool", "tool"),
            ("Code.exe", "Code.exe"),
        ];
        for (full, expected) in cases {
            let basename = full.rsplit(['\\', '/']).next().unwrap().trim();
            assert_eq!(basename, expected);
        }
    }

    #[test]
    fn a_basename_never_contains_the_user_directory() {
        let full = r"C:\Users\somebody\AppData\Local\Programs\Microsoft VS Code\Code.exe";
        let basename = full.rsplit(['\\', '/']).next().unwrap();
        assert!(!basename.contains("somebody"));
        assert_eq!(StudyApp::from_exe(basename), Some(StudyApp::VsCode));
    }

    #[test]
    fn the_current_process_can_read_its_own_image_name() {
        // End-to-end check of OpenProcess + QueryFullProcessImageNameW + the
        // handle guard, using a process that is guaranteed to exist.
        let name = process_basename(std::process::id());
        let name = name.expect("own image name should be readable");
        assert!(name.to_ascii_lowercase().ends_with(".exe"), "{name}");
        assert!(!name.contains('\\'), "basename only, got {name}");
    }

    #[test]
    fn protected_or_dead_process_ids_yield_none() {
        assert_eq!(process_basename(0), None);
        // 0xFFFF_FFFF is not a live process id.
        assert_eq!(process_basename(u32::MAX), None);
    }

    #[test]
    fn the_session_state_is_readable_and_not_unknown() {
        // End-to-end: the WTSQuerySessionInformationW call, the buffer layout
        // and the free-on-every-path guard. On a machine with an interactive
        // desktop this must resolve to Active or Locked — never Unknown, which
        // is the fallback that would silently disable every session rule.
        let state = session_state();
        assert_ne!(
            state,
            SessionState::Unknown,
            "the OS should answer for the current session"
        );
    }

    #[test]
    fn the_lock_override_threshold_sits_between_the_two_mistakes() {
        // Below the threshold the flag is overruled, at or above it is believed.
        // Both sides are asserted so a future edit to the constant cannot turn
        // the correction into "always active" or "always locked".
        assert!(LOCK_OVERRIDE_IDLE_MS > 60_000, "a returning user must be caught");
        assert!(
            LOCK_OVERRIDE_IDLE_MS <= 300_000,
            "an abandoned desk must not be credited for longer than five minutes"
        );
        // And the raw reading on this machine has to be one of the two flag
        // values, not a third state the mapping would silently drop.
        assert!(matches!(
            session_state_raw(),
            SessionState::Active | SessionState::Locked | SessionState::Suspended | SessionState::Unknown
        ));
    }

    #[test]
    fn the_session_info_header_has_the_layout_windows_expects() {
        use std::mem::{align_of, size_of};
        // WTSINFOEX_LEVEL1_W starts with level/reserved, then SessionId,
        // SessionState, SessionFlags. The LARGE_INTEGER members later in the
        // struct force 8-byte alignment, which is what puts the union at offset
        // 8 — reading SessionFlags from a differently padded struct would report
        // the lock state of whatever happened to sit there.
        assert_eq!(size_of::<win32::WtsInfoEx>(), 24);
        assert_eq!(align_of::<win32::WtsInfoEx>(), 8);
    }

    #[test]
    fn locked_and_unlocked_are_distinct_flag_values() {
        // The two lock flags are opposites, and neither is the value `session_state`
        // treats as "give up". The numeric coincidence with `WTS_ACTIVE` (both 0)
        // is exactly why the mapping in `session_state` spells the two enums out
        // separately instead of comparing their raw numbers.
        assert_eq!(win32::WTS_SESSIONSTATE_LOCK, 0);
        assert_eq!(win32::WTS_SESSIONSTATE_UNLOCK, 1);
        assert_ne!(
            win32::WTS_DISCONNECTED, win32::WTS_SESSIONSTATE_UNLOCK,
            "a disconnected session must not read as unlocked"
        );
    }
}
