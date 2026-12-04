//! One orderly shutdown, reachable from every exit path.
//!
//! Closing the window is not quitting: it hides to the tray so the study timer
//! keeps running. A real quit — the tray item, or the OS ending the session —
//! funnels through [`shutdown`], which stops the sampler, flushes any round the
//! tracker had finished but not yet written, and checkpoints the SQLite WAL
//! before the process goes away. The guard makes a second call a no-op, which
//! matters because `RunEvent::Exit` follows `app.exit()`.

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::{AppHandle, Manager};

use crate::awareness_commands::ManagedAwareness;
use crate::window_runtime::WindowRuntime;

pub struct LifecycleState {
    quitting: AtomicBool,
    shutdown: AtomicBool,
}

impl LifecycleState {
    pub const fn new() -> Self {
        Self {
            quitting: AtomicBool::new(false),
            shutdown: AtomicBool::new(false),
        }
    }
}

impl Default for LifecycleState {
    fn default() -> Self {
        Self::new()
    }
}

pub fn is_quitting(app: &AppHandle) -> bool {
    app.try_state::<LifecycleState>()
        .map(|state| state.quitting.load(Ordering::SeqCst))
        .unwrap_or(false)
}

/// Mark the process as exiting, flush, then leave the event loop.
pub fn request_quit(app: &AppHandle) {
    if let Some(state) = app.try_state::<LifecycleState>() {
        state.quitting.store(true, Ordering::SeqCst);
    }
    shutdown(app);
    app.exit(0);
}

/// Idempotent shutdown. Safe to call from the IPC thread, the event loop and the
/// `Drop` path of a test harness.
pub fn shutdown(app: &AppHandle) {
    let Some(state) = app.try_state::<LifecycleState>() else {
        return;
    };
    if state.shutdown.swap(true, Ordering::SeqCst) {
        return;
    }

    // Stop the sampler first: it is the only writer, so once it is joined the
    // history connection has no competing user and the checkpoint is final.
    if let Some(managed) = app.try_state::<ManagedAwareness>() {
        managed.state.shutdown();
    }

    if let Some(runtime) = app.try_state::<WindowRuntime>() {
        runtime.persist();
    }
}
