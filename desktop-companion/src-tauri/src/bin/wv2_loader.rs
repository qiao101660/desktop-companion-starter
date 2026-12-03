use std::io::Write;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{CoreWebView2EnvironmentOptions, *};

fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

unsafe extern "system" fn wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// Boot the WebView2 runtime with nothing but the official loader.
///
/// The point is to separate "WebView2 is broken on this machine" from
/// "the loader Tauri links cannot talk to this runtime". If this succeeds where
/// the app fails, the fix lives in the loader; if it dies the same way, the
/// runtime itself is the variable.
fn main() {
    let port = std::env::args()
        .skip(1)
        .find_map(|a| a.strip_prefix("--debug-port=").and_then(|v| v.parse::<u32>().ok()))
        .unwrap_or(0);

    let user_data = std::env::temp_dir().join(format!("usagi-loader-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&user_data);

    let mut out = std::io::stdout();
    let _ = writeln!(out, "data dir: {}", user_data.display());

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    // A real window: WebView2 environment creation is happy without one, but
    // controller creation is not, and the crash under investigation happens
    // during early browser startup either way.
    let class = HSTRING::from("UsagiLoaderProbe");
    let hwnd = unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            lpszClassName: PCWSTR(wide("UsagiLoaderProbe").as_ptr()),
            hInstance: GetModuleHandleW(PCWSTR::null()).unwrap_or_default().into(),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let created = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            PCWSTR(wide("UsagiLoaderProbe").as_ptr()),
            PCWSTR(wide("Usagi Loader Probe").as_ptr()),
            WS_OVERLAPPEDWINDOW,
            100,
            100,
            400,
            300,
            None,
            None,
            GetModuleHandleW(PCWSTR::null()).ok().map(Into::into),
            None,
        )
        .unwrap_or_default();
        // A hidden window is enough for environment creation; controller creation
        // needs a real HWND but not a visible one.
        if !std::env::args().any(|a| a == "--no-window-visible") {
            let _ = ShowWindow(created, SW_SHOWNORMAL);
        }
        created
    };
    let _ = class;
    let _ = writeln!(out, "hwnd: {:?}", hwnd.0);

    // Three ways to get the port to the browser. They are not equivalent on
    // this machine, which is the whole point of the probe:
    //   options  : ICoreWebView2EnvironmentOptions.AdditionalBrowserArguments
    //   env      : WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
    //   options-no-port : the control, to prove WebView2 boots at all
    let mode = std::env::args()
        .find_map(|a| a.strip_prefix("--mode=").map(str::to_string))
        .unwrap_or_else(|| "options".to_string());
    let features = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection";
    // `--extra` lets the probe try candidate flag sets without a rebuild. The
    // crash being chased is `FATAL:...gpu_data_manager_impl_private.cc:404:
    // GPU process isn't usable. Goodbye.`, so the interesting candidates are
    // the software-rendering toggles Chromium itself documents.
    let mut flags = features.to_string();
    if let Some(extra) = std::env::args().find_map(|a| a.strip_prefix("--extra=").map(str::to_string)) {
        flags.push(' ');
        flags.push_str(&extra);
    }
    let features = flags.as_str();
    let port_arg = if port > 0 {
        format!(" --remote-debugging-port={port}")
    } else {
        String::new()
    };
    let args = match mode.as_str() {
        "options-no-port" => features.to_string(),
        "env" => {
            std::env::set_var(
                "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
                format!("{features}{port_arg}"),
            );
            features.to_string()
        }
        _ => format!("{features}{port_arg}"),
    };
    let _ = writeln!(out, "mode: {mode}  args: {args}");

    // A DevTools endpoint can be exposed on TCP (`--remote-debugging-port`) or
    // on inherited handles (`--remote-debugging-pipe`). The first one is what
    // every WebView2 wrapper uses; the second needs no listening socket.
    if std::env::args().any(|a| a == "--pipe-probe") {
        let probe_dir = std::env::temp_dir().join(format!("usagi-pipe-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&probe_dir);
        let probe_options = CoreWebView2EnvironmentOptions::default();
        unsafe {
            probe_options.set_additional_browser_arguments(
                "--remote-debugging-pipe --disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection"
                    .to_string(),
            );
        }
        let probe: ICoreWebView2EnvironmentOptions = ICoreWebView2EnvironmentOptions::from(probe_options);
        let state = std::sync::Arc::new(std::sync::Mutex::new(String::from("pending")));
        let reporter = state.clone();
        let hr = unsafe {
            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                &HSTRING::from(probe_dir.as_os_str()),
                &probe,
                &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |code, _env| {
                    *reporter.lock().unwrap() = format!("{code:?}");
                    Ok(())
                })),
            )
        };
        let mut probe_msg = MSG::default();
        let wait_until = std::time::Instant::now() + std::time::Duration::from_secs(8);
        while std::time::Instant::now() < wait_until && state.lock().unwrap().as_str() == "pending" {
            unsafe {
                while PeekMessageW(&mut probe_msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&probe_msg);
                    DispatchMessageW(&probe_msg);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        let _ = writeln!(out, "pipe env hr={hr:?} handler={}", state.lock().unwrap());
        let _ = out.flush();
    }

    let options = unsafe {
        let options = CoreWebView2EnvironmentOptions::default();
        options.set_additional_browser_arguments(args.clone());
        // The default target version is the SDK's own (much newer) build. Ask
        // for the *installed* runtime instead: a mismatch makes the loader pick
        // a browser it cannot actually boot on a machine that only has one
        // EdgeWebView channel.
        if std::env::args().any(|a| a == "--no-target-version") {
            options.set_target_compatible_browser_version(String::new());
        }
        if std::env::args().any(|a| a == "--channel-fixed") {
            options.set_channel_search_kind(COREWEBVIEW2_CHANNEL_SEARCH_KIND_MOST_STABLE);
        }
        ICoreWebView2EnvironmentOptions::from(options)
    };

    let done = std::sync::Arc::new(std::sync::Mutex::new(None::<bool>));
    let slot = done.clone();
    let env_slot: std::sync::Arc<std::sync::Mutex<Option<ICoreWebView2Environment>>> =
        std::sync::Arc::new(std::sync::Mutex::new(None));
    let env_writer = env_slot.clone();
    let result = unsafe {
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &HSTRING::from(user_data.as_os_str()),
            &options,
            &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |code, _env| {
                eprintln!("[handler] hr={:?}", code);
                if let Some(env) = _env {
                    *env_writer.lock().unwrap() = Some(env);
                }
                *slot.lock().unwrap() = Some(code.is_ok());
                Ok(())
            })),
        )
    };

    let mut message = MSG::default();
    let mut attempts = 0;
    while attempts < 200 {
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        if done.lock().unwrap().is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
        attempts += 1;
    }

    let outcome = *done.lock().unwrap();
    let _ = writeln!(out, "handler ran: {}", outcome.is_some());
    let _ = writeln!(out, "CreateCoreWebView2EnvironmentWithOptions -> {result:?}");
    let _ = writeln!(out, "environment ready: {outcome:?}");
    let _ = writeln!(out, "check http://127.0.0.1:{port}/json/version");

    // Keep the message pump alive so the browser process stays up long enough
    // for a caller to query DevTools.
    // Creating the controller is what actually boots the browser process. Without
    // it the environment object exists but no renderer is started.
    if let Some(env) = env_slot.lock().unwrap().clone() {
        let created = std::sync::Arc::new(std::sync::Mutex::new(false));
        let flag = created.clone();
        let controller_slot: std::sync::Arc<std::sync::Mutex<Option<ICoreWebView2Controller>>> =
            std::sync::Arc::new(std::sync::Mutex::new(None));
        let controller_writer = controller_slot.clone();
        let hr = unsafe {
            env.CreateCoreWebView2Controller(
                hwnd,
                &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
                    move |code, _controller| {
                        eprintln!("[controller] hr={:?}", code);
                        if let Some(controller) = _controller {
                            *controller_writer.lock().unwrap() = Some(controller);
                        }
                        *flag.lock().unwrap() = true;
                        Ok(())
                    },
                )),
            )
        };
        let _ = writeln!(out, "CreateCoreWebView2Controller -> {hr:?}");
        let wait_until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while std::time::Instant::now() < wait_until && !*created.lock().unwrap() {
            unsafe {
                while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        let _ = writeln!(out, "controller created: {}", *created.lock().unwrap());

        // A controller exists but it has no content yet: an empty controller is
        // exactly what makes the browser process walk away. Give it a document
        // and then screenshot the controller instead of the screen (the host
        // session's CopyFromScreen comes back all black because the window is
        // not in the interactive input desktop).
        if let Some(controller) = controller_slot.lock().unwrap().clone() {
            let loaded = std::sync::Arc::new(std::sync::Mutex::new(false));
            let loaded_flag = loaded.clone();
            let core = unsafe { controller.CoreWebView2() }.ok();
            let mut navigate_result = String::from("no CoreWebView2");
            if let Some(core) = core.clone() {
                if std::env::args().any(|a| a == "--html") {
                    navigate_result = unsafe {
                        match core.NavigateToString(&HSTRING::from(
                            "<!doctype html><meta charset=utf-8><title>usagi-probe</title>\
                             <body style='margin:0;background:#1b1b1f;color:#f7c9d8;\
                             font:16px sans-serif;display:flex;align-items:center;\
                             justify-content:center;height:100vh'>USAGI WEBVIEW2 PROBE</body>",
                        )) {
                            Ok(()) => "NavigateToString Ok".to_string(),
                            Err(e) => format!("NavigateToString err {e:?}"),
                        }
                    };
                } else if let Some(target) = std::env::args().find_map(|a| {
                    a.strip_prefix("--navigate=").map(str::to_string)
                }) {
                    navigate_result = unsafe {
                        match core.Navigate(&HSTRING::from(target)) {
                            Ok(()) => "Navigate Ok".to_string(),
                            Err(e) => format!("Navigate err {e:?}"),
                        }
                    };
                }
                let _ = writeln!(out, "navigate: {navigate_result}");
                if let Some(nav) = controller_slot.lock().unwrap().clone() {
                    let _ = nav;
                }
            }

            let wait_until = std::time::Instant::now() + std::time::Duration::from_secs(6);
            while std::time::Instant::now() < wait_until && !*loaded.lock().unwrap() {
                unsafe {
                    while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            let _ = &loaded_flag;
            let _ = writeln!(out, "load gate elapsed");
            let _ = out.flush();
        }

        // Which browser process did we actually get, and with what arguments?
        // The command line is only visible in the process table; WebView2 never
        // exposes it through COM.
        let needle = user_data.display().to_string().to_lowercase();
        let script = "(Get-CimInstance Win32_Process -Filter \"Name='msedgewebview2.exe'\" | ForEach-Object { [string]$_.ProcessId + '|' + $_.CommandLine }) -join [char]10";
        let listing = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .output();
        if let Ok(bytes) = listing {
            let text = String::from_utf8_lossy(&bytes.stdout);
            let mut found = 0;
            for line in text.lines() {
                if line.to_lowercase().contains(&needle) {
                    found += 1;
                    let _ = writeln!(out, "browser: {line}");
                }
            }
            if found == 0 {
                let _ = writeln!(out, "no browser process for this profile");
            }
        }
    }

    let give_up = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let mut tick = 0u32;
    while std::time::Instant::now() < give_up {
        tick += 1;
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
        // Report once a second whether the browser process is still alive: the
        // bugs worth distinguishing here are "never started" and "started then
        // exited", and only a time series tells them apart.
        if tick % 40 == 0 {
            let count = std::process::Command::new("powershell.exe")
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "(Get-CimInstance Win32_Process -Filter \"Name='msedgewebview2.exe'\" | Where-Object { $_.CommandLine -like '*usagi-loader*' } | Measure-Object).Count",
                ])
                .output();
            let n = count
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .unwrap_or_default();
            let _ = writeln!(out, "keep-alive t={}s browser={}", tick / 40, n);
            let _ = out.flush();
        }
    }
    let _ = PathBuf::new();
}
