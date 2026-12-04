pub mod awareness_commands;
pub mod context;
pub mod lifecycle;
pub mod pixel_hit;
pub mod single_instance;
pub mod tray;
pub mod window_runtime;
pub mod window_state;

use tauri::{Manager, PhysicalPosition, RunEvent, WindowEvent};

use awareness_commands::ManagedAwareness;
use window_state::{WindowState, WindowStore};

/// Whether this process was started for automated acceptance.
///
/// The window is still built — the frontend has to run somewhere — but a
/// headless run never needs a visible, always-on-top 200×324 panel, and on a
/// machine where `DwmSetWindowAttribute` or the transparent composition path is
/// unreliable an ever-topmost window is pure nuisance.
#[cfg(windows)]
fn debug_port() -> Option<u16> {
    // Read from the command line, not the environment: this machine's launchers
    // (Git Bash foreground assignments, PowerShell Start-Process) did not
    // reliably deliver `USAGI_*` variables to the process, while argv always
    // arrives intact.
    std::env::args()
        .skip(1)
        .find_map(|arg| arg.strip_prefix("--debug-port=").and_then(|v| v.parse::<u16>().ok()))
}

fn is_headless() -> bool {
    std::env::args().skip(1).any(|arg| arg == "--headless")
}

/// WebView2 user-data folder.
///
/// Passed on the command line by the acceptance run so it can hand each launch a
/// private directory and delete it afterwards. Without one the profile would be
/// the shared `%LOCALAPPDATA%\<identifier>\EBWebView`, which keeps whatever
/// state a previous killed run left behind.
fn profile_dir() -> Option<std::path::PathBuf> {
    std::env::args()
        .skip(1)
        .find_map(|arg| arg.strip_prefix("--profile-dir=").map(std::path::PathBuf::from))
}

/// Chromium switches the app always passes.
///
/// These disable three Edge-only browser UI overlays (the ellipsis menu, the PDF
/// toolbar and SmartScreen's page overlay). None of them is a GPU or sandbox
/// switch, and none of them narrows isolation: they hide furniture the app does
/// not want in a 200×324 borderless panel.
const BASE_FLAGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection";

/// The GPU-sandbox workaround, opt-in only.
///
/// History, so the next person does not have to rediscover it. On this machine
/// the stock configuration starts a WebView2 whose browser process stays up but
/// never navigates: `/json/list` reports `"url": ""`, no renderer child is
/// spawned, and the panel is a white rectangle that receives no `awareness:state`
/// event. The switch matrix below was re-measured for this round using *page
/// load* rather than process liveness — see `docs/webview2-diagnostics.md` for why
/// that distinction mattered:
///
/// | flags                          | page loaded |
/// |--------------------------------|-------------|
/// | (none, stock sandbox)          | no          |
/// | `--disable-gpu-sandbox`        | no          |
/// | `--in-process-gpu`             | no          |
/// | `--no-sandbox --disable-gpu`   | yes         |
/// | `--no-sandbox --use-angle=d3d11` | yes       |
/// | `--no-sandbox --use-angle=swiftshader` | yes |
/// | `--no-sandbox`                 | yes         |
///
/// Two facts follow. The renderer is what needs the sandbox dropped — a GPU-only
/// exemption does nothing, whatever the GPU backend. And the GPU backend itself is
/// irrelevant: d3d11, SwiftShader and no-GPU-at-all all load, so this is not a
/// driver fault.
///
/// **The default is still the stock, fully sandboxed configuration.** These
/// switches do not reach a normal launch: they are applied only when the launch
/// asks for them (`--gpu-fallback`) or when a debug port is open
/// (`--debug-port`, which the acceptance and screenshot runs use). That keeps the
/// diagnostic knobs out of the shipping configuration.
const FALLBACK_FLAGS: &str = "--no-sandbox";

/// Whether this launch asked for the GPU-sandbox fallback.
///
/// Two triggers, both explicit:
///
/// * `--gpu-fallback` — a human debugging a blank window passes this;
/// * `--debug-port=<n>` — the automated runs open a DevTools endpoint, and a
///   browser that dies half a second in makes every one of them fail for a
///   reason unrelated to what they are testing. Tying the fallback to the debug
///   port rather than to `cfg!(debug_assertions)` means a release build driven
///   over CDP behaves the same as a debug one.
fn wants_fallback() -> bool {
    match std::env::var("USAGI_GPU_FALLBACK").as_deref() {
        // Escape hatch for a diagnostic run: `USAGI_GPU_FALLBACK=0` forces the
        // stock configuration even when a debug port is open.
        Ok("0") | Ok("off") => return false,
        Ok("1") | Ok("on") => return true,
        _ => {}
    }
    std::env::args()
        .skip(1)
        .any(|arg| arg == "--gpu-fallback" || arg.starts_with("--debug-port="))
}

/// Build the main window.
///
/// The window is created here rather than by the config (`"create": false`).
/// Tauri builds config windows *before* calling `setup`, and a failure there
/// returns from the internal `setup` early — leaving the user's `setup` closure
/// silently unrun. Building it here means a failure is visible, and it lets the
/// acceptance run pass `--debug-port` for CDP without opening a second window.
#[cfg(windows)]
fn create_main_window(
    app: &tauri::AppHandle,
    initial: &WindowState,
) -> tauri::Result<tauri::WebviewWindow> {
    let headless = is_headless();
    let (width, height) = initial.mode.logical_size();

    let mut builder =
        tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::App("index.html".into()))
            .title("Desktop Companion")
            .inner_size(width, height)
            .min_inner_size(160.0, 260.0)
            .decorations(false)
            .transparent(true)
            .skip_taskbar(false)
            .shadow(false)
            .no_redirection_bitmap(true)
            // An acceptance run must never steal focus from whatever the
            // developer is doing, and must not float above other windows.
            .always_on_top(initial.always_on_top && !headless)
            .focused(!headless)
            // Shown after the restored position and click-through are applied,
            // so the window never appears in the default centre and jumps.
            .visible(false);

    // The profile has to be chosen before WebView2 starts, i.e. on the builder.
    if let Some(dir) = profile_dir() {
        builder = builder.data_directory(dir);
    }

    let mut browser_args = String::from(BASE_FLAGS);
    if let Some(port) = debug_port() {
        browser_args.push_str(&format!(" --remote-debugging-port={port}"));
    }
    if wants_fallback() {
        browser_args.push(' ');
        browser_args.push_str(FALLBACK_FLAGS);
    }
    builder = builder.additional_browser_args(&browser_args);

    if debug_port().is_some() && profile_dir().is_none() {
        // No explicit profile: keep the "one fresh directory per launch"
        // behaviour, because WebView2 binds its DevTools endpoint only while it
        // creates a profile — reusing one silently drops the port.
        let data_dir =
            std::env::temp_dir().join(format!("usagi-webview-{}-{}", std::process::id(), 0));
        builder = builder.data_directory(data_dir);
    }

    let window = builder.build()?;

    if initial.pixel_click_through {
        if let Ok(hwnd) = window.hwnd() {
            pixel_hit::set_enabled(hwnd.0 as isize, true);
        }
    }

    if !headless {
        if let Some((x, y)) = initial.position() {
            let size = window
                .inner_size()
                .unwrap_or(tauri::PhysicalSize::new(200, 324));
            let (x, y) = match window.current_monitor() {
                Ok(Some(monitor)) => {
                    let work = monitor.work_area();
                    window_state::clamp_origin(
                        x,
                        y,
                        size.width,
                        size.height,
                        window_state::WorkArea::new(
                            work.position.x,
                            work.position.y,
                            work.size.width as i32,
                            work.size.height as i32,
                        ),
                    )
                }
                _ => (x, y),
            };
            let _ = window.set_position(PhysicalPosition::new(x, y));
        }
        if initial.click_through {
            let _ = window.set_ignore_cursor_events(true);
        }
        if initial.position().is_none() {
            // First run: centre instead of letting the OS cascade the window.
            let _ = window.center();
        }
        window.show()?;
        // The builder was created hidden so the restored position could be
        // applied first; showing later does not re-acquire focus, and without
        // this the first click is spent activating the window instead of
        // reaching the character.
        let _ = window.set_focus();
    }

    Ok(window)
}

/// Start the awareness backend and register it as managed state.
///
/// The backend starts here rather than on the first command: the panel may
/// never be opened, and the timer must run anyway. A failure to start is not
/// fatal — the panel then reports `warming_up` rather than the window failing
/// to appear.
fn start_backend(app: &tauri::AppHandle) {
    #[cfg(windows)]
    {
        let state = awareness_commands::start_awareness(app);
        app.manage(ManagedAwareness::new(app.clone(), state));
    }
    #[cfg(not(windows))]
    {
        // Off Windows there is no sensor. The state still exists so the commands
        // resolve and the panel can show "sensing unavailable"; it never starts
        // a sampler.
        let dir = std::env::temp_dir().join("usagi-companion");
        let state = std::sync::Arc::new(context::AwarenessState::with_stores(
            context::SettingsStore::in_dir(dir.clone()),
            context::ipc::AwarenessConfig::default(),
            context::LoadOutcome::Defaults,
            &dir,
        ));
        app.manage(ManagedAwareness::new(app.clone(), state));
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // One process per session. A second launch brings the first window forward
    // and exits before it can open a second sampler, tray icon or SQLite writer.
    let instance = single_instance::acquire();
    if matches!(instance, single_instance::Acquire::AlreadyRunning) {
        single_instance::activate_existing();
        std::process::exit(0);
    }
    // Held until the process ends; dropping it would release the mutex while the
    // window is still open.
    let _instance = instance;

    // `Builder::setup` is deliberately unused. On this machine it never ran:
    // Tauri's internal `setup` (tauri-2.12.7/src/app.rs) marks `ran_setup`,
    // builds every config window with `?`, and only then calls the user hook —
    // so a window build that returns early skips the hook without a word.
    // Doing the same steps inline removes that coupling entirely.
    let builder = tauri::Builder::default().invoke_handler(tauri::generate_handler![
        awareness_commands::awareness_get_config,
        awareness_commands::awareness_set_config,
        awareness_commands::awareness_get_snapshot,
        awareness_commands::awareness_take_cues,
        awareness_commands::awareness_study_apps,
        awareness_commands::awareness_start_round,
        awareness_commands::awareness_pause,
        awareness_commands::awareness_resume,
        awareness_commands::awareness_finish_round,
        awareness_commands::awareness_accept_break,
        awareness_commands::awareness_snooze_break,
        awareness_commands::awareness_dismiss_break,
        awareness_commands::awareness_skip_break,
        awareness_commands::awareness_debug_force_break_due,
        awareness_commands::awareness_clear_history,
        window_runtime::window_get_status,
        window_runtime::window_set_mode,
        window_runtime::window_set_always_on_top,
        window_runtime::window_set_click_through,
        window_runtime::window_set_pixel_click_through,
        window_runtime::window_set_hit_mask,
        window_runtime::window_hide_to_tray,
        window_runtime::window_show,
        window_runtime::companion_set_paused,
        window_runtime::companion_open_study,
        window_runtime::app_quit,
        window_runtime::debug_tray_invoke,
        window_runtime::debug_window_note_position,
        window_runtime::debug_window_set_position,
        window_runtime::debug_window_metrics,
    ]);

    let app = match builder.build(tauri::generate_context!()) {
        Ok(app) => app,
        Err(error) => {
            let _ = std::fs::write(
                std::env::temp_dir().join("usagi-build-err.txt"),
                format!("build failed: {error}"),
            );
            panic!("error while building Desktop Companion: {error}");
        }
    };

    let handle = app.handle().clone();
    app.manage(lifecycle::LifecycleState::new());

    let data_dir = awareness_commands::resolve_data_dir(&handle);
    let initial_window_state = WindowStore::in_dir(&data_dir).load();
    app.manage(window_runtime::WindowRuntime::new(WindowStore::in_dir(
        &data_dir,
    )));

    start_backend(&handle);

    #[cfg(windows)]
    if let Err(error) = create_main_window(&handle, &initial_window_state) {
        let _ = std::fs::write(
            std::env::temp_dir().join("usagi-window-err.txt"),
            format!("window failed: {error}"),
        );
        panic!("error while creating the main window: {error}");
    }

    if let Err(error) = tray::build(&handle) {
        // A tray that cannot be created is a degraded UI, not a reason to lose
        // the timer: the window still works, only hide-to-tray is unavailable.
        let _ = std::fs::write(
            std::env::temp_dir().join("usagi-tray-err.txt"),
            format!("tray failed: {error}"),
        );
    }

    app.run(|handle, event| match event {
        // The X hides: the timer and the companion keep running. Only the tray
        // item (or an OS session end) actually quits.
        RunEvent::WindowEvent {
            label,
            event: WindowEvent::CloseRequested { api, .. },
            ..
        } if label == "main" => {
            if !lifecycle::is_quitting(handle) {
                api.prevent_close();
                window_runtime::hide_main(handle);
            }
        }
        RunEvent::WindowEvent {
            label,
            event: WindowEvent::Moved(position),
            ..
        } if label == "main" => {
            if let Some(runtime) = handle.try_state::<window_runtime::WindowRuntime>() {
                runtime.note_position(position.x, position.y);
            }
        }
        RunEvent::Exit => lifecycle::shutdown(handle),
        _ => {}
    });
}
