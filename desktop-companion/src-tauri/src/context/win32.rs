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
