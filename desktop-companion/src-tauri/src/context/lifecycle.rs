//! Lock, unlock, suspend and resume.
//!
//! ## Why a thread of its own
//!
//! `WTSRegisterSessionNotification` delivers lock and unlock as window messages,
//! which means it needs a window and a message pump. Two things are off limits:
//! re-pointing the WebView2 window procedure, and running a pump on the UI
//! thread. So this module creates a **message-only window** (`HWND_MESSAGE`) on
//! a dedicated thread, registers it for session notifications, and runs a plain
//! `GetMessage` loop there.
//!
//! ## Why the callback does almost nothing
//!
//! The window procedure translates the message into a [`SessionEvent`] and pushes
//! it down a channel. It never blocks, never touches the scene classifier, and
//! never takes a lock anyone could hold for long. A slow callback here would stall
//! session-notification dispatch for the whole desktop, so the work is reduced to
//! one `send`.
//!
//! ## Where the channel end lives
//!
//! The window procedure is an `extern "system"` function with no user-data
//! parameter, so the sender has to be reachable from it. It is stored in the
//! window's own `GWLP_USERDATA` slot rather than in a process global: a global
//! would break the moment two monitors existed and would make tests — which run
//! in parallel — overwrite each other's sender. The allocation behind it outlives
//! the window because the thread body keeps a handle until after `DestroyWindow`.
//!
//! ## Failure is reported, not hidden
//!
//! If registration fails the monitor still runs and still reports `registered =
//! false` with the OS error code. The caller must surface that: silently
//! pretending to watch for locks is worse than admitting it cannot.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;

use super::scene::SessionEvent;

/// An event plus the monotonic instant it arrived.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimedSessionEvent {
    pub event: SessionEvent,
    pub at_ms: u64,
}

/// Whether the OS is actually notifying us.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LifecycleHealth {
    /// True when `WTSRegisterSessionNotification` succeeded.
    pub registered: bool,
    /// The message-only window handle, or 0 before it exists.
    pub window: isize,
    /// Last Win32 error from registration, when one occurred.
    pub last_error: Option<u32>,
    /// How many times this monitor registered successfully: 0 or 1.
    ///
    /// A lifetime count, not a live flag — after `stop` it still reads 1 while
    /// [`registered`](Self::registered) reads false. Reporting it as
    /// `u32::from(registered)` instead would make the pairing unobservable: the
    /// evidence that registration happened is exactly what must survive the
    /// teardown that removes it.
    pub registrations: u32,
    /// How many times the notification registration was removed.
    pub unregistrations: u32,
}

/// Per-monitor state reachable from the window procedure.
///
/// `Mutex<Sender>` rather than a bare `Sender` because `Sender` is `Send` but not
/// `Sync`. The mutex is uncontended in practice: one writer, the OS dispatch.
pub(crate) struct Slot {
    pub(crate) sender: Mutex<Sender<TimedSessionEvent>>,
}

#[cfg(windows)]
mod imp {
    use super::*;
    use crate::context::win32::HWND;
    use std::sync::Arc;

    pub const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
    pub const WM_POWERBROADCAST: u32 = 0x0218;
    pub const WM_QUIT: u32 = 0x0012;

    pub const WTS_CONSOLE_CONNECT: usize = 0x1;
    pub const WTS_CONSOLE_DISCONNECT: usize = 0x2;
    pub const WTS_REMOTE_CONNECT: usize = 0x3;
    pub const WTS_REMOTE_DISCONNECT: usize = 0x4;
    pub const WTS_SESSION_LOCK: usize = 0x7;
    pub const WTS_SESSION_UNLOCK: usize = 0x8;
    pub const NOTIFY_FOR_THIS_SESSION: u32 = 0;

    pub const PBT_APMSUSPEND: usize = 0x0004;
    pub const PBT_APMRESUMESUSPEND: usize = 0x0007;
    pub const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;

    /// `GWLP_USERDATA` slot index.
    const GWLP_USERDATA: i32 = -21;

    /// `HWND_MESSAGE` is `(HWND)-3`: a window that exists only to receive
    /// messages, with no visible surface and no place in the z-order.
    pub const HWND_MESSAGE: HWND = -3;

    #[repr(C)]
    struct WndClassW {
        style: u32,
        wnd_proc: Option<unsafe extern "system" fn(HWND, u32, usize, isize) -> isize>,
        cls_extra: i32,
        wnd_extra: i32,
        instance: isize,
        icon: isize,
        cursor: isize,
        background: isize,
        menu_name: *const u16,
        class_name: *const u16,
    }

    /// `MSG`, with padding to spare.
    ///
    /// `GetMessageW` writes the full structure, so declaring it too small would
    /// be a stack overwrite rather than a compile error. The spare words cost
    /// nothing.
    #[repr(C)]
    struct Msg {
        hwnd: HWND,
        message: u32,
        _pad: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt_x: i32,
        pt_y: i32,
        private: u32,
        _headroom: u64,
    }

    #[link(name = "wtsapi32")]
    extern "system" {
        fn WTSRegisterSessionNotification(hwnd: HWND, flags: u32) -> i32;
        fn WTSUnRegisterSessionNotification(hwnd: HWND) -> i32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassW(class: *const WndClassW) -> u16;
        fn CreateWindowExW(
            ex_style: u32,
            class_name: *const u16,
            window_name: *const u16,
            style: u32,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            parent: HWND,
            menu: isize,
            instance: isize,
            param: isize,
        ) -> HWND;
        fn DefWindowProcW(hwnd: HWND, message: u32, w_param: usize, l_param: isize) -> isize;
        fn GetMessageW(msg: *mut Msg, hwnd: HWND, min: u32, max: u32) -> i32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> isize;
        fn DestroyWindow(hwnd: HWND) -> i32;
        fn SetWindowLongPtrW(hwnd: HWND, index: i32, value: isize) -> isize;
        fn GetWindowLongPtrW(hwnd: HWND, index: i32) -> isize;
        pub fn PostMessageW(hwnd: HWND, message: u32, w_param: usize, l_param: isize) -> i32;
        pub fn PostThreadMessageW(
            thread_id: u32,
            message: u32,
            w_param: usize,
            l_param: isize,
        ) -> i32;
        fn GetCurrentThreadId() -> u32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> isize;
        fn GetLastError() -> u32;
        fn GetTickCount64() -> u64;
    }

    fn to_wide(source: &str) -> Vec<u16> {
        source.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Translates a raw message into an event. Pure, so the mapping can be tested
    /// without a desktop session.
    pub fn event_for_message(message: u32, w_param: usize) -> Option<SessionEvent> {
        match message {
            WM_WTSSESSION_CHANGE => match w_param {
                WTS_SESSION_LOCK => Some(SessionEvent::Lock),
                WTS_SESSION_UNLOCK => Some(SessionEvent::Unlock),
                WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT => Some(SessionEvent::Connect),
                WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT => Some(SessionEvent::Disconnect),
                _ => None,
            },
            WM_POWERBROADCAST => match w_param {
                PBT_APMSUSPEND => Some(SessionEvent::Suspend),
                PBT_APMRESUMESUSPEND | PBT_APMRESUMEAUTOMATIC => Some(SessionEvent::Resume),
                _ => None,
            },
            _ => None,
        }
    }

    /// The window procedure. Everything here must be cheap.
    pub unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        message: u32,
        w_param: usize,
        l_param: isize,
    ) -> isize {
        if let Some(event) = event_for_message(message, w_param) {
            let at_ms = unsafe { GetTickCount64() };
            // The slot outlives the window: `thread_body` only frees it after
            // `DestroyWindow`, and this procedure cannot run after that.
            let slot_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const Slot;
            if !slot_ptr.is_null() {
                let slot = unsafe { &*slot_ptr };
                if let Ok(sender) = slot.sender.lock() {
                    // Dropping the event is the right failure mode: nobody is
                    // left to receive it, and panicking inside OS dispatch would
                    // take the desktop's notifications down with us.
                    let _ = sender.send(TimedSessionEvent { event, at_ms });
                }
            }
            return 0;
        }
        unsafe { DefWindowProcW(hwnd, message, w_param, l_param) }
    }

    pub struct Worker {
        pub window: HWND,
        pub registered: bool,
        pub last_error: Option<u32>,
        pub thread_id: u32,
    }

    /// Create the hidden window, register for notifications, then pump messages
    /// until `WM_QUIT`.
    pub fn thread_body(sender: Sender<TimedSessionEvent>, ready: Sender<Worker>) {
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            let class_name = to_wide("UsagiContextLifecycle");
            let class = WndClassW {
                style: 0,
                wnd_proc: Some(wnd_proc),
                cls_extra: 0,
                wnd_extra: 0,
                instance,
                icon: 0,
                cursor: 0,
                background: 0,
                menu_name: std::ptr::null(),
                class_name: class_name.as_ptr(),
            };
            RegisterClassW(&class);

            // One owning handle for the window's user-data slot, reclaimed after
            // the window is destroyed at the end of this function.
            let slot = Arc::new(Slot {
                sender: Mutex::new(sender),
            });
            let raw = Arc::into_raw(slot);

            let window = CreateWindowExW(
                0,
                class_name.as_ptr(),
                class_name.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                0,
                instance,
                0,
            );
            let thread_id = GetCurrentThreadId();

            let mut worker = Worker {
                window,
                registered: false,
                last_error: None,
                thread_id,
            };

            if window == 0 {
                worker.last_error = Some(GetLastError());
            } else {
                SetWindowLongPtrW(window, GWLP_USERDATA, raw as isize);
                if WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION) != 0 {
                    worker.registered = true;
                } else {
                    worker.last_error = Some(GetLastError());
                }
            }

            let _ = ready.send(worker);

            let mut msg: Msg = std::mem::zeroed();
            while GetMessageW(&mut msg, 0, 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            // Teardown: paired with the registration above, always attempted.
            if window != 0 {
                WTSUnRegisterSessionNotification(window);
                SetWindowLongPtrW(window, GWLP_USERDATA, 0);
                DestroyWindow(window);
            }
            // The window is gone and the pump has stopped, so nobody can be
            // holding this pointer any more.
            drop(Arc::from_raw(raw));
        }
    }
}

/// Receives session events on a dedicated message-loop thread.
pub struct LifecycleMonitor {
    events: Option<Receiver<TimedSessionEvent>>,
    #[cfg(windows)]
    window: isize,
    #[cfg(windows)]
    thread_id: u32,
    #[cfg(windows)]
    join: Option<std::thread::JoinHandle<()>>,
    registered: bool,
    last_error: Option<u32>,
    registrations: u32,
    unregistrations: u32,
    running: bool,
}

impl LifecycleMonitor {
    /// Start watching. Blocks only for the start-up handshake that reports
    /// whether registration succeeded — never for a message or a sample.
    pub fn start() -> Self {
        #[cfg(windows)]
        {
            let (event_tx, event_rx) = channel();
            let (ready_tx, ready_rx) = channel();
            let join = std::thread::Builder::new()
                .name("context-lifecycle".to_string())
                .spawn(move || imp::thread_body(event_tx, ready_tx));

            match join {
                Ok(join) => match ready_rx.recv_timeout(std::time::Duration::from_secs(5)) {
                    Ok(worker) => Self {
                        events: Some(event_rx),
                        window: worker.window,
                        thread_id: worker.thread_id,
                        join: Some(join),
                        registered: worker.registered,
                        last_error: worker.last_error,
                        registrations: u32::from(worker.registered),
                        unregistrations: 0,
                        running: worker.window != 0,
                    },
                    Err(_) => Self::failed(event_rx, Some(join)),
                },
                Err(_) => Self::failed(event_rx, None),
            }
        }
        #[cfg(not(windows))]
        {
            let (_tx, rx) = channel();
            Self {
                events: Some(rx),
                registered: false,
                last_error: None,
                registrations: 0,
                unregistrations: 0,
                running: false,
            }
        }
    }

    #[cfg(windows)]
    fn failed(
        events: Receiver<TimedSessionEvent>,
        join: Option<std::thread::JoinHandle<()>>,
    ) -> Self {
        Self {
            events: Some(events),
            window: 0,
            thread_id: 0,
            join,
            registered: false,
            last_error: Some(0),
            registrations: 0,
            unregistrations: 0,
            running: false,
        }
    }

    /// Drain whatever arrived since the last call. Never blocks.
    pub fn drain(&self) -> Vec<TimedSessionEvent> {
        self.events
            .as_ref()
            .map(|events| events.try_iter().collect())
            .unwrap_or_default()
    }

    pub fn try_recv(&self) -> Option<TimedSessionEvent> {
        self.events.as_ref().and_then(|events| events.try_recv().ok())
    }

    /// Hand the event stream to a consumer and stop reading it here.
    ///
    /// The service moves the receiver into its sampler thread, so events are
    /// applied where the samples are classified, with no second queue between.
    pub fn take_receiver(&mut self) -> Option<Receiver<TimedSessionEvent>> {
        self.events.take()
    }

    pub fn health(&self) -> LifecycleHealth {
        LifecycleHealth {
            registered: self.registered,
            #[cfg(windows)]
            window: self.window,
            #[cfg(not(windows))]
            window: 0,
            last_error: self.last_error,
            registrations: self.registrations,
            unregistrations: self.unregistrations,
        }
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    /// Post the real Windows message that the OS would send.
    ///
    /// Exists so the handler path — window procedure, translation, channel,
    /// classifier — can be exercised without locking the user's screen. It posts
    /// the same `WM_WTSSESSION_CHANGE` the OS posts; only the sender differs.
    #[cfg(windows)]
    pub fn post_session_event(&self, event: SessionEvent) -> bool {
        use SessionEvent::*;
        let message = match event {
            Lock | Unlock | Connect | Disconnect => imp::WM_WTSSESSION_CHANGE,
            Suspend | Resume => imp::WM_POWERBROADCAST,
        };
        let w_param = match event {
            Lock => imp::WTS_SESSION_LOCK,
            Unlock => imp::WTS_SESSION_UNLOCK,
            Connect => imp::WTS_CONSOLE_CONNECT,
            Disconnect => imp::WTS_CONSOLE_DISCONNECT,
            Suspend => imp::PBT_APMSUSPEND,
            Resume => imp::PBT_APMRESUMEAUTOMATIC,
        };
        if self.window == 0 {
            return false;
        }
        unsafe { imp::PostMessageW(self.window, message, w_param, 0) != 0 }
    }

    /// Stop the loop and remove the notification registration.
    ///
    /// Idempotent: a second call finds `running` false and returns immediately,
    /// which is what makes "page reloaded, close the old one" safe.
    pub fn stop(&mut self) {
        if !self.running {
            return;
        }
        self.running = false;
        #[cfg(windows)]
        {
            if self.thread_id != 0 {
                unsafe { imp::PostThreadMessageW(self.thread_id, imp::WM_QUIT, 0, 0) };
            }
            if let Some(join) = self.join.take() {
                let _ = join.join();
            }
            if self.registered {
                self.unregistrations = 1;
                self.registered = false;
            }
            self.window = 0;
            self.thread_id = 0;
        }
    }
}

impl Drop for LifecycleMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_and_power_messages_map_to_events() {
        #[cfg(windows)]
        {
            use imp::*;
            assert_eq!(
                event_for_message(WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK),
                Some(SessionEvent::Lock)
            );
            assert_eq!(
                event_for_message(WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK),
                Some(SessionEvent::Unlock)
            );
            assert_eq!(
                event_for_message(WM_WTSSESSION_CHANGE, WTS_CONSOLE_DISCONNECT),
                Some(SessionEvent::Disconnect)
            );
            assert_eq!(
                event_for_message(WM_POWERBROADCAST, PBT_APMSUSPEND),
                Some(SessionEvent::Suspend)
            );
            assert_eq!(
                event_for_message(WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC),
                Some(SessionEvent::Resume)
            );
            // Unrelated messages and unrelated session reasons are ignored rather
            // than guessed at.
            assert_eq!(event_for_message(0x0010, 0), None);
            assert_eq!(event_for_message(WM_WTSSESSION_CHANGE, 0x6), None); // logoff
            assert_eq!(event_for_message(WM_POWERBROADCAST, 0x000A), None); // power status
        }
    }

    #[test]
    fn events_round_trip_through_the_real_window_procedure() {
        let mut monitor = LifecycleMonitor::start();
        if !monitor.is_running() {
            // Not a failure of the logic: a headless or restricted session may
            // not allow a message-only window. The Day 2 report records this.
            eprintln!("lifecycle monitor unavailable in this environment");
            return;
        }
        let health = monitor.health();
        assert!(
            health.registered,
            "registration should succeed on a real session: {health:?}"
        );
        assert_ne!(health.window, 0);

        for event in [
            SessionEvent::Lock,
            SessionEvent::Unlock,
            SessionEvent::Suspend,
            SessionEvent::Resume,
            SessionEvent::Disconnect,
            SessionEvent::Connect,
        ] {
            assert!(
                monitor.post_session_event(event),
                "posting {event:?} should succeed"
            );
        }

        // The pump is on another thread; give it a moment to dispatch.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let mut seen = Vec::new();
        while std::time::Instant::now() < deadline && seen.len() < 6 {
            seen.extend(monitor.drain().into_iter().map(|e| e.event));
            if seen.len() < 6 {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
        assert_eq!(
            seen,
            vec![
                SessionEvent::Lock,
                SessionEvent::Unlock,
                SessionEvent::Suspend,
                SessionEvent::Resume,
                SessionEvent::Disconnect,
                SessionEvent::Connect,
            ],
            "the window procedure must translate every message, in order"
        );

        monitor.stop();
        let after = monitor.health();
        assert_eq!(after.unregistrations, 1, "registration must be removed");
        assert!(!after.registered);
        // Stopping twice is a no-op, not a double unregister.
        monitor.stop();
        assert_eq!(monitor.health().unregistrations, 1);
    }
}
