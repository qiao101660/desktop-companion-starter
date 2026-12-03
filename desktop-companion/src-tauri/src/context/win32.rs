//! The handful of Win32 calls this layer needs, declared directly.
//!
//! These are declared by hand instead of pulling in a binding crate so the
//! exact types are visible next to the code that uses them: every struct here is
//! passed to the OS by pointer, and a wrong field order would be a silent memory
//! bug rather than a compile error. The set is deliberately tiny.

#![allow(non_snake_case, non_camel_case_types)]

pub type HWND = isize;
pub type HANDLE = isize;
pub type HMONITOR = isize;

/// `RECT`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// `MONITORINFO`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct MonitorInfo {
    pub cb_size: u32,
    pub rc_monitor: Rect,
    pub rc_work: Rect,
    pub dw_flags: u32,
}

/// `SYSTEMTIME`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemTime {
    pub year: u16,
    pub month: u16,
    pub day_of_week: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    pub milliseconds: u16,
}

/// `LASTINPUTINFO`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct LastInputInfo {
    pub cb_size: u32,
    /// Tick count of the last input, in the same 32-bit space as `GetTickCount`.
    pub dw_time: u32,
}

/// `PROCESS_QUERY_LIMITED_INFORMATION`
///
/// The least privileged access right that still allows reading the image name.
/// `PROCESS_QUERY_INFORMATION` would demand elevation against some protected
/// processes; using the limited right keeps the sensor working unprivileged.
pub const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

/// `MONITOR_DEFAULTTONEAREST`
pub const MONITOR_DEFAULTTONEAREST: u32 = 2;

/// `DWMWA_EXTENDED_FRAME_BOUNDS`
pub const DWMWA_EXTENDED_FRAME_BOUNDS: u32 = 9;

/// `WTS_INFO_CLASS::WTSSessionInfoEx`
///
/// The only class that carries `SessionFlags`, which is where the lock state
/// lives. `WTSSessionInfo` reports the connect state alone and cannot tell a
/// locked session from an unlocked one.
pub const WTS_SESSION_INFO_EX: u32 = 25;

/// `WTS_CURRENT_SESSION`
pub const WTS_CURRENT_SESSION: u32 = 0xFFFF_FFFF;

/// `WTS_CONNECTSTATE_CLASS::WTSActive`
pub const WTS_ACTIVE: i32 = 0;
/// `WTS_CONNECTSTATE_CLASS::WTSDisconnected`
pub const WTS_DISCONNECTED: i32 = 4;

/// `WTS_SESSIONSTATE_LOCK` / `WTS_SESSIONSTATE_UNLOCK`.
pub const WTS_SESSIONSTATE_LOCK: i32 = 0;
pub const WTS_SESSIONSTATE_UNLOCK: i32 = 1;

/// The head of `WTSINFOEXW`, up to and including `SessionFlags`.
///
/// Only the first three fields of `WTSINFOEX_LEVEL1_W` are read; the rest are
/// fixed-size strings and `LARGE_INTEGER` timestamps this layer has no use for.
/// The union in `WTSINFOEXW` is 8-byte aligned because of those `LARGE_INTEGER`
/// members, so `Level` is followed by four bytes of padding — getting that wrong
/// would read the session id from the wrong offset and silently report a state
/// for a session that is not this one.
#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, Default)]
pub struct WtsInfoEx {
    pub level: u32,
    pub reserved: u32,
    pub session_id: u32,
    pub session_state: i32,
    pub session_flags: i32,
}

#[link(name = "user32")]
extern "system" {
    pub fn GetForegroundWindow() -> HWND;
    pub fn GetWindowThreadProcessId(hwnd: HWND, process_id: *mut u32) -> u32;
    pub fn GetWindowRect(hwnd: HWND, rect: *mut Rect) -> i32;
    pub fn IsZoomed(hwnd: HWND) -> i32;
    pub fn IsIconic(hwnd: HWND) -> i32;
    pub fn GetLastInputInfo(info: *mut LastInputInfo) -> i32;
    pub fn MonitorFromWindow(hwnd: HWND, flags: u32) -> HMONITOR;
    pub fn GetMonitorInfoW(monitor: HMONITOR, info: *mut MonitorInfo) -> i32;
    pub fn GetLocalTime(time: *mut SystemTime);
    /// `DPI_AWARENESS_CONTEXT` is an opaque handle; -4 is PER_MONITOR_AWARE_V2.
    pub fn SetProcessDpiAwarenessContext(value: isize) -> i32;
}

#[link(name = "shcore")]
extern "system" {
    /// Pre-1607 fallback. `PROCESS_PER_MONITOR_DPI_AWARE` is 2.
    pub fn SetProcessDpiAwareness(value: i32) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    pub fn OpenProcess(access: u32, inherit: i32, process_id: u32) -> HANDLE;
    pub fn QueryFullProcessImageNameW(
        process: HANDLE,
        flags: u32,
        buffer: *mut u16,
        size: *mut u32,
    ) -> i32;
    pub fn CloseHandle(handle: HANDLE) -> i32;
    pub fn GetTickCount() -> u32;
    pub fn GetTickCount64() -> u64;
}

#[link(name = "dwmapi")]
extern "system" {
    pub fn DwmGetWindowAttribute(
        hwnd: HWND,
        attribute: u32,
        value: *mut core::ffi::c_void,
        size: u32,
    ) -> i32;
}

#[link(name = "wtsapi32")]
extern "system" {
    /// Reads a session property into a buffer the caller must free with
    /// [`WTSFreeMemory`]. `server` is `WTS_CURRENT_SERVER_HANDLE`, which is null.
    pub fn WTSQuerySessionInformationW(
        server: HANDLE,
        session_id: u32,
        info_class: u32,
        buffer: *mut *mut u16,
        bytes_returned: *mut u32,
    ) -> i32;
    pub fn WTSFreeMemory(memory: *mut core::ffi::c_void);
}
