# Day 6 window / tray / lifecycle research

Read-only investigation for the root agent. No product source was modified.

## 1. What is already available offline

| Item | Status |
|---|---|
| `tauri` 2.12.7 | locked |
| `tray-icon` 0.25.1 | in `Cargo.lock`, but **feature disabled** |
| `muda` 0.20.0 | in `Cargo.lock` (menu backend) |
| `tauri-plugin-single-instance` 2.5.5 | crate source cached in `C:\Users\dell\.cargo\registry\src`, **not in Cargo.lock** |
| `image` 0.25.10 / `png` 0.18.1 | cached; `tauri` `image-png` feature is optional |
| `@tauri-apps/api` 2.12.5 | installed in `node_modules` |

Required `Cargo.toml` changes:

```toml
tauri = { version = "2", features = ["tray-icon", "image-png"] }
tauri-plugin-single-instance = "2"
```

`image-png` is only needed if decoding a PNG file at runtime. Using
`app.default_window_icon()` avoids a custom decode path, but keeping `image-png`
is cheap and makes a bundled `icons/icon.png` usable directly.

## 2. Exact Tauri APIs verified in the vendored source

### Window

`tauri::WebviewWindow`:

- `hide()`, `show()`, `is_visible()`, `set_focus()`
- `set_always_on_top(bool)`, `is_always_on_top()`
- `set_size(LogicalSize|PhysicalSize)`, `inner_size()`, `outer_position()`
- `set_position(LogicalPosition|PhysicalPosition)`
- `start_dragging()` (already used by `UsagiScene.ts:1093`)
- `set_ignore_cursor_events(bool)` (whole-window click-through)
- `set_skip_taskbar(bool)`
- `close()` (destroy window)
- `hwnd()` on Windows

Builder (used in `create_main_window`):

- `.position(x, y)`, `.inner_size(w, h)`, `.visible(bool)`, `.focused(bool)`
- `.always_on_top(bool)`, `.transparent(true)`, `.decorations(false)`

Monitor:

- `app.primary_monitor()`, `app.available_monitors()`,
  `app.monitor_from_point(x, y)`
- `Monitor::{position,size,scale_factor,name}`. There is no work-area field;
  clamp with a 24 px margin.

### Tray

```rust
use tauri::{
    menu::{MenuBuilder, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Manager,
};

let pause = MenuItem::with_id(app, "pause", "暂停主动陪伴", true, None::<&str>)?;
let menu = MenuBuilder::new(app)
    .text("show", "显示乌萨奇")
    .text("hide", "隐藏到托盘")
    .item(&pause)
    .text("study", "打开学习面板")
    .separator()
    .text("quit", "退出程序")
    .build()?;

TrayIconBuilder::with_id("main-tray")
    .icon(app.default_window_icon().unwrap().clone())
    .tooltip("USAGI Desktop Companion")
    .menu(&menu)
    .show_menu_on_left_click(false)
    .on_menu_event(|app, event| match event.id.as_ref() { ... })
    .on_tray_icon_event(|tray, event| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event {
            show_main(tray.app_handle());
        }
    })
    .build(app)?;
```

`MenuItem` is cheaply cloneable; keep the pause/resume item in managed state and
call `set_text("恢复主动陪伴")` after toggling, or rebuild the menu with
`tray.set_menu(Some(menu))`. Menu item IDs are strings (`MenuId`).

`TrayIconBuilder` must be built after the app exists (inside `run()` after
`create_main_window`), not inside `Builder::setup`.

### Run events / close semantics

`app.run(|handle, event| ...)` already exists in `lib.rs`.

```rust
tauri::RunEvent::WindowEvent { label, event, .. } => {
    if label == "main" {
        if let tauri::WindowEvent::CloseRequested { api, .. } = event {
            if !quitting.load(Ordering::SeqCst) {
                api.prevent_close();
                hide_to_tray(handle);
            }
        }
    }
}
tauri::RunEvent::ExitRequested { api, code, .. } => {
    if code.is_none() && !quitting.load(Ordering::SeqCst) {
        api.prevent_exit();
        hide_to_tray(handle);
    }
}
tauri::RunEvent::Exit => {
    save_window_state(handle);
    if let Some(managed) = handle.try_state::<ManagedAwareness>() {
        managed.state.stop();
        // add AwarenessState::close_history() as described below
    }
}
```

The close button in `App.vue` should call `desktop_hide_to_tray`, not
`getCurrentWindow().close()`. Real quit is only the tray item / `desktop_quit`.

## 3. Recommended module layout

New `src-tauri/src/desktop.rs`:

```rust
pub const EVENT_OPEN_STUDY: &str = "desktop:open-study";
pub const EVENT_COMPANION_PAUSED: &str = "desktop:companion-paused";
pub const EVENT_VISIBILITY: &str = "desktop:visibility";
pub const EVENT_MODE: &str = "desktop:mode";

pub enum WindowMode { Pet, Study }

pub struct DesktopState {
    pub quitting: AtomicBool,
    pub paused: AtomicBool,
    pub click_through: AtomicBool,
    pub mode: Mutex<WindowMode>,
    pub pause_item: Mutex<Option<MenuItem<tauri::Wry>>>,
}

pub fn install_tray(app: &AppHandle) -> tauri::Result<()>;
pub fn restore_window_state(app: &AppHandle) -> Option<SavedWindow>;
pub fn save_window_state(app: &AppHandle);
pub fn show_main(app: &AppHandle);
pub fn hide_to_tray(app: &AppHandle);
pub fn apply_mode(app: &AppHandle, mode: WindowMode) -> tauri::Result<()>;
pub fn set_click_through(app: &AppHandle, enabled: bool) -> tauri::Result<()>;
pub fn quit_app(app: &AppHandle);
```

Commands in `desktop.rs`, registered with `generate_handler!`:

- `desktop_get_state() -> DesktopSnapshot`
- `desktop_show()`, `desktop_hide_to_tray()`
- `desktop_set_mode(mode: String)` (`pet` | `study`)
- `desktop_toggle_always_on_top() -> bool`
- `desktop_set_click_through(enabled: bool)`
- `desktop_toggle_companion_paused() -> bool`
- `desktop_open_study_panel()`
- `desktop_quit()`

`DesktopSnapshot` should include `visible`, `x`, `y`, `width`, `height`,
`mode`, `alwaysOnTop`, `clickThrough`, `paused`, `trayReady`, for tests and for
Vue initial reconciliation.

## 4. Window modes and geometry

- Pet: `200 x 324` (current).
- Study: `420 x 680` (the design coordinate system already used by
  `shellStyle`; `App.vue` scales the 420x680 shell to the current window).

When changing size, anchor the *avatar*, not the top-left corner:

```text
new_x = old_x - (new_w - old_w) / 2
new_y = old_y - (new_h - old_h)
```

then clamp the resulting rectangle to the monitor containing the old center.
This keeps the bunny's feet and face at the same desktop position, and the pet
mode remains the default on every launch. Persist only the pet rectangle; study
mode is derived. The first launch is centered (`center: true` semantics).

`App.vue::toggleStudyPanel` should:

1. flip `studyOpen`;
2. call `desktop_set_mode(studyOpen ? "study" : "pet")`;
3. let the existing `resize` listener update `shellStyle`.

Do not resize on debug panel or bubble; only the study drawer is a mode.

## 5. Position persistence

File: `<data-dir>/window-state.json` where `<data-dir>` is the same directory
as settings/history (`--data-dir=` / `USAGI_DATA_DIR` / `app_data_dir()`).

```json
{
  "x": 1200,
  "y": 640,
  "width": 200,
  "height": 324,
  "alwaysOnTop": true,
  "savedAtUnix": 1760000000
}
```

Rules:

- Read before `builder.build()`; if the rectangle intersects no monitor,
  discard it and center.
- Save on `WindowEvent::Moved` with a 250 ms debounce, on mode change, on hide,
  and on `RunEvent::Exit`. Writes go to a temp file then rename to avoid a
  truncated document.
- Coordinates are physical pixels. A DPI change may shift the window; clamping
  prevents it from becoming unreachable. Log the saved scale factor if desired.

## 6. Tray behavior

| Menu item | Action |
|---|---|
| 显示乌萨奇 | `show()` + `set_focus()` + emit `desktop:visibility true` |
| 隐藏到托盘 | `hide()` + emit `desktop:visibility false` |
| 暂停/恢复主动陪伴 | toggle `DesktopState.paused`; emit `desktop:companion-paused`; update item text |
| 打开学习面板 | show window, emit `desktop:open-study`; frontend opens drawer and calls study mode |
| 退出程序 | set `quitting=true`; stop awareness; `app.exit(0)` |

Left click tray shows the window; right click opens the menu. Double-click is
Windows-only and redundant.

Hiding must not stop the study sampler: the user may hide the pet while still
studying. It should pause *proactive* behavior only (frontend), not the timer.
Real quit is the only path that stops the sampler.

## 7. Companion pause wiring

Rust emits `desktop:companion-paused` with a boolean. `App.vue` adds:

```ts
const unlistenPause = await listen<boolean>("desktop:companion-paused", (e) => {
  behavior.setProactiveEnabled(!e.payload);
});
```

Recommended `BehaviorDirector.setProactiveEnabled(enabled)`:

- `enabled=false`: `scheduler.pause("companion_paused")`, suppress proactive
  messages, and do not apply autonomous intents;
- `enabled=true`: resume scheduling with fresh bounded delays, not the old
  overdue deadlines.

Keep user interactions working while paused (a pet touch still responds), and
keep timer/study events updating the baseline. This matches "暂停主动陪伴",
not "freeze the character".

## 8. Single instance

Use the cached plugin:

```rust
let builder = tauri::Builder::default()
    .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
        desktop::show_main(app);
        let _ = app.emit("desktop:second-instance", ());
    }))
    // ... invoke_handler
```

The plugin must be registered before other plugins. The second process exits
immediately after the callback; it never builds a window. The callback should
show/unminimize the existing window and focus it once.

Fallback if the dependency cannot be resolved offline: a `Local\` named mutex
via `CreateMutexW` (`Win32_System_Threading`) plus `FindWindowW` /
`ShowWindow` / `SetForegroundWindow`. The plugin is preferable because it
already owns the Windows mutex lifecycle and runs cleanup before exit.

## 9. Transparent click-through: two levels

### Level A (safe, ship first): whole-window ghost mode

`window.set_ignore_cursor_events(true)`. The whole 200x324 window becomes
non-interactive; clicks pass through completely. Restore is only possible from
the tray ("关闭点击穿透"). This is the escape hatch and is easy to test
(`WS_EX_TRANSPARENT` style + `GetCursorPos` hit test).

### Level B (true transparent-area pass-through): window region

To keep the bunny/UI clickable while the transparent background passes clicks,
apply a Win32 window region:

1. Frontend measures the union of `AvatarStage` projected bounds, top bar,
   mood bar, HUD, speech bubble and study drawer in CSS pixels.
2. Convert to physical pixels and invoke `desktop_set_passthrough_regions`.
3. Rust builds a region with `CreateRectRgn` + `CombineRgn(RGN_OR)` and calls
   `SetWindowRgn(hwnd, region, true)`.
4. When disabled, `SetWindowRgn(hwnd, null, true)`.

Required Windows features: `Win32_Graphics_Gdi` (plus existing
`Win32_Foundation`). This clips *rendering* to the region too, so a stale region
can cut an ear during an animation. Update at ~10 Hz and immediately on mode,
panel, bubble or resize changes. This is the only way to get per-area
click-through with WebView2 without replacing the window.

Recommendation: implement Level A now and test it end-to-end; implement Level B
only if time allows, behind a separate opt-in setting, and mark any part not
verified on the real desktop as NOT TESTED. Do not claim full per-pixel
click-through from `set_ignore_cursor_events` alone.

## 10. Frontend wiring

`App.vue`:

- Replace the close button handler with `invoke("desktop_hide_to_tray")`.
- Minimize can stay as-is.
- Add a small toolbar "置顶" button for `desktop_toggle_always_on_top`.
- On mount, subscribe to `desktop:open-study`, `desktop:companion-paused`,
  `desktop:visibility`, `desktop:mode`; keep every `UnlistenFn` and call it in
  `onBeforeUnmount`.
- On `desktop:open-study`: set `studyOpen=true`, `settingsOpen=false`, then
  `invoke("desktop_set_mode", { mode: "study" })`.
- On `desktop:visibility false`: pause the behavior frame loop (cancel rAF) but
  keep the WebView and timer alive; on true, restart it. This is the
  "BehaviorScheduler 安全停止/恢复" path for tray hiding.
- Expose `window.__usagiDesktop` in DEV with `{ invoke }` helpers so the
  lifecycle E2E can drive the same commands over CDP without global Tauri.

Check `src-tauri/capabilities/default.json`: custom commands work without ACL
entries; if any `@tauri-apps/api/window` method is called directly from Vue,
add the matching `core:window:allow-*` permission. Doing all window operations
in Rust avoids widening the capability file.

## 11. Lifecycle cleanup gaps found

- `AwarenessState::stop()` exists and is idempotent. Call it on `RunEvent::Exit`.
- `StudyHistory` owns a `rusqlite::Connection` inside
  `AwarenessState.inner.history: Mutex<Option<StudyHistory>>`. Add
  `AwarenessState::close_history()` that does `take()` and drops the
  connection; call after `stop()`. This makes the SQLite close deterministic
  instead of relying on process teardown.
- `ContextService::stop()` already joins the sampler and bumps the generation;
  no second service is created because `AwarenessState::ensure_started` holds
  the service lock.
- `App.vue::onBeforeUnmount` already cancels `requestAnimationFrame` and calls
  `behavior.dispose()`. Tray hide must additionally pause it without unmount;
  real quit destroys the webview.
- `useStudyPanel` disposes both Tauri subscriptions and removes `pagehide` /
  `beforeunload` listeners; new desktop listeners must follow the same pattern.

## 12. Test plan for `native-lifecycle-e2e.mjs`

With `--debug-port` and `--data-dir` (diagnostic environment only):

1. **Show/hide**: invoke `desktop_hide_to_tray`, assert
   `desktop_get_state().visible === false` and process alive; invoke
   `desktop_show`, assert visible.
2. **Tray actions**: invoke the same handler functions behind menu IDs
   (`desktop_debug_tray_action("pause")` etc.); assert menu state + emitted
   event + `paused` flag. Real OS clicking remains a manual/NOT TESTED item.
3. **Click-through**: enable, read `WS_EX_TRANSPARENT` via Win32 probe, disable,
   verify style cleared. Do not click through with automation while enabled.
4. **Drag vs interaction**: use CDP pointer drag on the avatar and assert the
   window moved; a short rub must emit `dragEnd`/pet and not move the window.
5. **Study mode**: assert 200x324 -> 420x680, avatar anchor preserved, close
   returns to 200x324.
6. **Position persistence**: move window, quit, relaunch with same `--data-dir`,
   assert position restored; place off-screen, relaunch, assert centered.
7. **Single instance**: launch a second exe with the same data dir; assert it
   exits quickly, the first window becomes visible, and only one sampler
   (`GET /json/list` target count / process count) exists.
8. **Repeat launch/quit**: 3 cycles, assert no orphan `desktop-companion.exe`,
   no duplicate tray icon, and `window-state.json` remains valid.
9. **SQLite exit**: start a round/finish it, quit, reopen the database and
   assert the round is present; abrupt-kill variant relies on WAL and must be
   reported separately.
10. **Debug/Release**: same test against `target/debug` and `target/release`.
11. **Stock sandbox**: separate probe; do not count diagnostic-mode passes.

## 13. Risks / gotchas

- Tray icon creation can fail if the icon has zero size or is fully
  transparent; use the bundled 32x32/256x256 icon and log the error instead of
  panicking.
- `show_menu_on_left_click(false)` is required for left-click-to-show.
- A hidden window does not emit resize; mode changes while hidden should update
  state and be applied on next show.
- `set_ignore_cursor_events(true)` makes the tray the only recovery path; never
  persist click-through across launches as enabled by default.
- `SetWindowRgn` clipping is in physical pixels and must be recomputed after
  DPI/monitor changes.
- Do not call `app.exit()` while holding the awareness service lock; stop the
  sampler first.
- `RunEvent::ExitRequested` also fires for Windows shutdown; allow it when
  `code.is_some()` or when the session is ending, otherwise hide would block
  shutdown.
