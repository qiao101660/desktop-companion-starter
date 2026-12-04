//! Window modes, tray-driven visibility, click-through and the commands the
//! frontend uses to ask for them.
//!
//! Everything here is one owner ([`WindowRuntime`]) plus thin commands. The
//! mode switch is the only place that resizes the window; the frontend never
//! calls `set_size` itself, so the persisted state and the live window cannot
//! disagree.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, PhysicalSize};

use crate::window_state::{
    anchored_origin, clamp_origin, WindowMode, WindowState, WindowStore, WorkArea,
};

pub const EVENT_PAUSED: &str = "usagi:companion-paused";
pub const EVENT_OPEN_STUDY: &str = "usagi:open-study";
pub const EVENT_MODE: &str = "usagi:window-mode";
pub const EVENT_CLICK_THROUGH: &str = "usagi:click-through";
pub const EVENT_PIXEL_CLICK_THROUGH: &str = "usagi:pixel-click-through";

/// How often a drag may write the position file. The final position is always
/// written on exit, so the debounce only bounds writes during a drag.
const SAVE_INTERVAL: Duration = Duration::from_millis(600);

pub struct WindowRuntime {
    store: WindowStore,
    state: Mutex<WindowState>,
    paused: AtomicBool,
    last_save: Mutex<Option<Instant>>,
}

impl WindowRuntime {
    pub fn new(store: WindowStore) -> Self {
        let state = store.load();
        Self {
            store,
            state: Mutex::new(state),
            paused: AtomicBool::new(false),
            last_save: Mutex::new(None),
        }
    }

    fn snapshot(&self) -> WindowState {
        self.state
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    fn update(&self, change: impl FnOnce(&mut WindowState)) {
        if let Ok(mut guard) = self.state.lock() {
            change(&mut guard);
        }
    }

    pub fn paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::SeqCst);
    }

    pub fn note_position(&self, x: i32, y: i32) {
        self.update(|state| {
            state.x = Some(x);
            state.y = Some(y);
        });
        let due = self
            .last_save
            .lock()
            .map(|guard| {
                guard
                    .map(|at| at.elapsed() >= SAVE_INTERVAL)
                    .unwrap_or(true)
            })
            .unwrap_or(false);
        if due {
            self.persist();
        }
    }

    pub fn persist(&self) {
        let state = self.snapshot();
        let _ = self.store.save(&state);
        if let Ok(mut guard) = self.last_save.lock() {
            *guard = Some(Instant::now());
        }
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WindowStatus {
    pub mode: WindowMode,
    pub always_on_top: bool,
    pub click_through: bool,
    pub pixel_click_through: bool,
    pub hit_mask_ready: bool,
    pub visible: bool,
    pub paused: bool,
    pub x: Option<i32>,
    pub y: Option<i32>,
}

fn window_of(app: &AppHandle) -> Option<tauri::WebviewWindow> {
    app.get_webview_window("main")
}

pub fn status(app: &AppHandle) -> WindowStatus {
    let runtime = app.state::<WindowRuntime>();
    let state = runtime.snapshot();
    let window = window_of(app);
    WindowStatus {
        mode: state.mode,
        always_on_top: window
            .as_ref()
            .and_then(|w| w.is_always_on_top().ok())
            .unwrap_or(state.always_on_top),
        click_through: state.click_through,
        pixel_click_through: state.pixel_click_through,
        hit_mask_ready: crate::pixel_hit::has_mask(),
        visible: window
            .as_ref()
            .and_then(|w| w.is_visible().ok())
            .unwrap_or(false),
        paused: runtime.paused(),
        x: state.x,
        y: state.y,
    }
}

/// Resize and re-anchor for a mode. Bottom-centre stays put so the character is
/// not lifted off the taskbar and no part is cropped by the screen edge.
pub fn apply_mode(app: &AppHandle, mode: WindowMode) -> Result<WindowStatus, String> {
    if let Some(window) = window_of(app) {
        let scale = window.scale_factor().unwrap_or(1.0);
        let (logical_w, logical_h) = mode.logical_size();
        let physical = PhysicalSize::new(
            (logical_w * scale).round() as u32,
            (logical_h * scale).round() as u32,
        );
        let old_position = window
            .outer_position()
            .unwrap_or(PhysicalPosition::new(0, 0));
        let old_size = window.inner_size().unwrap_or(PhysicalSize::new(200, 324));
        let (mut x, mut y) = anchored_origin(
            old_position.x,
            old_position.y,
            (old_size.width, old_size.height),
            (physical.width, physical.height),
        );
        if let Ok(Some(monitor)) = window.current_monitor() {
            let work = monitor.work_area();
            (x, y) = clamp_origin(
                x,
                y,
                physical.width,
                physical.height,
                WorkArea::new(
                    work.position.x,
                    work.position.y,
                    work.size.width as i32,
                    work.size.height as i32,
                ),
            );
        }
        window
            .set_size(LogicalSize::new(logical_w, logical_h))
            .map_err(|error| error.to_string())?;
        window
            .set_position(PhysicalPosition::new(x, y))
            .map_err(|error| error.to_string())?;
        let runtime = app.state::<WindowRuntime>();
        runtime.update(|state| {
            state.mode = mode;
            state.x = Some(x);
            state.y = Some(y);
        });
        runtime.persist();
    } else {
        let runtime = app.state::<WindowRuntime>();
        runtime.update(|state| state.mode = mode);
        runtime.persist();
    }
    let _ = app.emit(EVENT_MODE, serde_json::json!({ "mode": mode.as_str() }));
    Ok(status(app))
}

pub fn set_click_through(app: &AppHandle, enabled: bool) -> Result<WindowStatus, String> {
    if enabled && status(app).pixel_click_through {
        set_pixel_click_through(app, false)?;
    }
    if let Some(window) = window_of(app) {
        window
            .set_ignore_cursor_events(enabled)
            .map_err(|error| error.to_string())?;
    }
    let runtime = app.state::<WindowRuntime>();
    runtime.update(|state| state.click_through = enabled);
    runtime.persist();
    let _ = app.emit(
        EVENT_CLICK_THROUGH,
        serde_json::json!({ "enabled": enabled }),
    );
    let _ = crate::tray::sync_menu(app);
    Ok(status(app))
}

/// Transparent-area hit testing. Only the pixels the frontend reports as
/// non-empty (plus its chrome rectangles) accept input; everything else is
/// `HTTRANSPARENT` and reaches the window below.
pub fn set_pixel_click_through(app: &AppHandle, enabled: bool) -> Result<WindowStatus, String> {
    if enabled && status(app).click_through {
        set_click_through(app, false)?;
    }
    if let Some(window) = window_of(app) {
        if let Ok(hwnd) = window.hwnd() {
            let handle = hwnd.0 as isize;
            let _ = window.run_on_main_thread(move || {
                crate::pixel_hit::set_enabled(handle, enabled);
            });
        }
    }
    if !enabled {
        crate::pixel_hit::clear_mask();
    }
    let runtime = app.state::<WindowRuntime>();
    runtime.update(|state| state.pixel_click_through = enabled);
    runtime.persist();
    let _ = app.emit(
        EVENT_PIXEL_CLICK_THROUGH,
        serde_json::json!({ "enabled": enabled }),
    );
    let _ = crate::tray::sync_menu(app);
    Ok(status(app))
}

pub fn set_always_on_top(app: &AppHandle, enabled: bool) -> Result<WindowStatus, String> {
    if let Some(window) = window_of(app) {
        window
            .set_always_on_top(enabled)
            .map_err(|error| error.to_string())?;
    }
    let runtime = app.state::<WindowRuntime>();
    runtime.update(|state| state.always_on_top = enabled);
    runtime.persist();
    Ok(status(app))
}

pub fn show_main(app: &AppHandle) {
    if let Some(window) = window_of(app) {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

pub fn hide_main(app: &AppHandle) {
    if let Some(window) = window_of(app) {
        let _ = window.hide();
    }
}

pub fn set_paused(app: &AppHandle, paused: bool) {
    let runtime = app.state::<WindowRuntime>();
    runtime.set_paused(paused);
    let _ = app.emit(EVENT_PAUSED, serde_json::json!({ "paused": paused }));
    let _ = crate::tray::sync_menu(app);
}

pub fn open_study(app: &AppHandle) {
    show_main(app);
    let _ = app.emit(EVENT_OPEN_STUDY, serde_json::json!({}));
}

// --- commands ---------------------------------------------------------------

#[tauri::command]
pub fn window_get_status(app: AppHandle) -> WindowStatus {
    status(&app)
}

#[tauri::command]
pub fn window_set_mode(app: AppHandle, mode: String) -> Result<WindowStatus, String> {
    let mode = WindowMode::parse(&mode).ok_or_else(|| format!("unknown window mode: {mode}"))?;
    apply_mode(&app, mode)
}

#[tauri::command]
pub fn window_set_always_on_top(app: AppHandle, enabled: bool) -> Result<WindowStatus, String> {
    set_always_on_top(&app, enabled)
}

/// Whole-window click-through.
///
/// This is the honest level the window can support without clipping its own
/// rendering: while enabled every click goes to whatever is underneath, and the
/// tray menu is the way back. Per-pixel transparency is explicitly out of scope
/// and is recorded as NOT TESTED rather than implied by this switch.
#[tauri::command]
pub fn window_set_click_through(app: AppHandle, enabled: bool) -> Result<WindowStatus, String> {
    set_click_through(&app, enabled)
}

#[tauri::command]
pub fn window_set_pixel_click_through(
    app: AppHandle,
    enabled: bool,
) -> Result<WindowStatus, String> {
    set_pixel_click_through(&app, enabled)
}

#[tauri::command]
pub fn window_set_hit_mask(
    app: AppHandle,
    mask: crate::pixel_hit::HitMaskPayload,
) -> Result<bool, String> {
    let runtime = app.state::<WindowRuntime>();
    if !runtime.snapshot().pixel_click_through {
        return Ok(false);
    }
    crate::pixel_hit::set_mask(mask)?;
    Ok(true)
}

#[tauri::command]
pub fn window_hide_to_tray(app: AppHandle) -> WindowStatus {
    hide_main(&app);
    status(&app)
}

#[tauri::command]
pub fn window_show(app: AppHandle) -> WindowStatus {
    show_main(&app);
    status(&app)
}

#[tauri::command]
pub fn companion_set_paused(app: AppHandle, paused: bool) -> WindowStatus {
    set_paused(&app, paused);
    status(&app)
}

#[tauri::command]
pub fn companion_open_study(app: AppHandle) -> WindowStatus {
    open_study(&app);
    status(&app)
}

/// The one real exit. Hiding sets visibility only; this stops the sampler,
/// flushes SQLite and then asks the event loop to finish.
#[tauri::command]
pub fn app_quit(app: AppHandle) {
    crate::lifecycle::request_quit(&app);
}

/// Drive a tray menu item through the same handler a real click uses.
///
/// Real tray clicks cannot be synthesised reliably from an automated run (the
/// icon lives in the notification area, not in the window's input queue), so the
/// acceptance run exercises this instead and the real click stays manual. Debug
/// builds only: it can exit the app.
#[tauri::command]
pub fn debug_tray_invoke(app: AppHandle, id: String) -> Result<WindowStatus, String> {
    if !cfg!(debug_assertions) {
        return Err("debug_only".into());
    }
    crate::tray::handle_menu(&app, &id);
    Ok(status(&app))
}

#[tauri::command]
pub fn debug_window_note_position(app: AppHandle, x: i32, y: i32) -> WindowStatus {
    let runtime = app.state::<WindowRuntime>();
    runtime.note_position(x, y);
    runtime.persist();
    status(&app)
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowMetrics {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f64,
}

/// Move the real window. Debug-only: production placement is either a user drag
/// or the mode anchor.
#[tauri::command]
pub fn debug_window_set_position(app: AppHandle, x: i32, y: i32) -> Result<WindowStatus, String> {
    if !cfg!(debug_assertions) {
        return Err("debug_only".into());
    }
    if let Some(window) = window_of(&app) {
        window
            .set_position(PhysicalPosition::new(x, y))
            .map_err(|error| error.to_string())?;
    }
    let runtime = app.state::<WindowRuntime>();
    runtime.note_position(x, y);
    runtime.persist();
    Ok(status(&app))
}

/// Physical geometry as the OS sees it, for DPI and multi-monitor checks.
#[tauri::command]
pub fn debug_window_metrics(app: AppHandle) -> Result<WindowMetrics, String> {
    if !cfg!(debug_assertions) {
        return Err("debug_only".into());
    }
    let window = window_of(&app).ok_or_else(|| "no main window".to_string())?;
    let position = window.outer_position().map_err(|error| error.to_string())?;
    let size = window.inner_size().map_err(|error| error.to_string())?;
    Ok(WindowMetrics {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
        scale_factor: window.scale_factor().unwrap_or(1.0),
    })
}
