//! One process per desktop session.
//!
//! Two copies would mean two samplers, two tray icons and two writers on the
//! same SQLite file, so the second launch activates the first window and exits
//! before the Tauri builder runs. A session-local named mutex is used rather
//! than `tauri-plugin-single-instance` so the behaviour is available offline and
//! does not add a dependency to the lockfile.

/// Held for the process lifetime; the mutex dies with the handle.
pub struct InstanceGuard {
    #[cfg(windows)]
    handle: windows::Win32::Foundation::HANDLE,
}

// The handle is an owned kernel object, safe to move; it is never used from two
// threads at once.
unsafe impl Send for InstanceGuard {}

pub enum Acquire {
    First(InstanceGuard),
    AlreadyRunning,
}

#[cfg(windows)]
pub fn acquire() -> Acquire {
    acquire_named("Local\\UsagiDesktopCompanion-com.personal.desktopcompanion")
}

#[cfg(windows)]
pub fn acquire_named(name: &str) -> Acquire {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;

    let name: Vec<u16> = format!("{name}\0").encode_utf16().collect();
    // SAFETY: the name is a valid NUL-terminated wide string and stays alive
    // across the call; no security attributes are requested.
    let handle = unsafe { CreateMutexW(None, false, PCWSTR::from_raw(name.as_ptr())) };
    match handle {
        Ok(handle) => {
            // CreateMutexW succeeds and sets ERROR_ALREADY_EXISTS when another
            // process owns the name, so the error is read immediately after.
            let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
            if already {
                unsafe {
                    let _ = CloseHandle(handle);
                }
                Acquire::AlreadyRunning
            } else {
                Acquire::First(InstanceGuard { handle })
            }
        }
        Err(_) => {
            // If the mutex cannot be created, failing open is safer than
            // refusing to start: the app still works, it just loses the guard.
            Acquire::First(InstanceGuard {
                handle: windows::Win32::Foundation::HANDLE::default(),
            })
        }
    }
}

#[cfg(not(windows))]
pub fn acquire() -> Acquire {
    Acquire::First(InstanceGuard {})
}

#[cfg(not(windows))]
pub fn acquire_named(_name: &str) -> Acquire {
    acquire()
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        if !self.handle.is_invalid() {
            // SAFETY: the handle was created by CreateMutexW and is owned here.
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(self.handle);
            }
        }
    }
}

/// Bring the already-running window forward. Best effort: the title is the one
/// Tauri gives the main window, and a miss simply leaves the user where they are.
#[cfg(windows)]
pub fn activate_existing() {
    use windows::core::PCWSTR;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
    };

    let title: Vec<u16> = "Desktop Companion\0".encode_utf16().collect();
    // SAFETY: both arguments are valid NUL-terminated wide strings or null.
    let hwnd = unsafe { FindWindowW(PCWSTR::null(), PCWSTR::from_raw(title.as_ptr())) };
    if let Ok(hwnd) = hwnd {
        unsafe {
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

#[cfg(not(windows))]
pub fn activate_existing() {}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn the_second_acquire_is_rejected_and_dropping_releases_the_name() {
        let name = format!(
            "Local\\UsagiSingleInstanceTest-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        );
        let first = acquire_named(&name);
        assert!(matches!(first, Acquire::First(_)));
        assert!(matches!(acquire_named(&name), Acquire::AlreadyRunning));
        drop(first);
        assert!(matches!(acquire_named(&name), Acquire::First(_)));
    }
}
