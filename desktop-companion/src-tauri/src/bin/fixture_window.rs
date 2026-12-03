//! Creates a real window of a requested kind and reports how the production
//! fullscreen rule judges it.
//!
//! The point is to test the rule against windows that genuinely exist, rather
//! than against rectangles typed into a unit test. Each run builds one window,
//! lets it settle, prints the frame and monitor rectangles alongside the verdict,
//! and exits — or stays alive with `--hold` so another process can classify it.
//!
//! The Win32 declarations here are duplicated from the library on purpose: this
//! is a fixture, and keeping it self-contained means the measurement tool cannot
//! accidentally share a bug with the code it is measuring.

#[cfg(windows)]
fn main() {
    imp::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("fixture_window is Windows only");
    std::process::exit(2);
}

#[cfg(windows)]
mod imp {
    #![allow(non_snake_case, non_camel_case_types)]

    use std::time::{Duration, Instant};

    use desktop_companion_lib::context::{window_geometry, Foreground, Rect, WindowsContextSource};

    // --- Win32 ------------------------------------------------------------

    type HWND = isize;
    type HINSTANCE = isize;
    type HMONITOR = isize;
    type HBRUSH = isize;

    #[repr(C)]
    struct WndClassW {
        style: u32,
        lpfn_wnd_proc: Option<unsafe extern "system" fn(HWND, u32, usize, isize) -> isize>,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: HINSTANCE,
        h_icon: isize,
        h_cursor: isize,
        hbr_background: HBRUSH,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Msg {
        hwnd: HWND,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt_x: i32,
        pt_y: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct MonitorInfo {
        cb_size: u32,
        rc_monitor: Rect,
        rc_work: Rect,
        dw_flags: u32,
    }

    const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
    const WS_POPUP: u32 = 0x8000_0000;
    const WS_VISIBLE: u32 = 0x1000_0000;
    const CW_USEDEFAULT: i32 = 0x8000_0000u32 as i32;
    const SW_SHOW: i32 = 5;
    const SW_MAXIMIZE: i32 = 3;
    const SW_MINIMIZE: i32 = 6;
    const PM_REMOVE: u32 = 0x0001;
    const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: isize = -4;
    const DPI_AWARENESS_CONTEXT_UNAWARE: isize = -1;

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
            instance: HINSTANCE,
            param: isize,
        ) -> HWND;
        fn ShowWindow(hwnd: HWND, command: i32) -> i32;
        fn UpdateWindow(hwnd: HWND) -> i32;
        fn PeekMessageW(msg: *mut Msg, hwnd: HWND, min: u32, max: u32, remove: u32) -> i32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> isize;
        fn DefWindowProcW(hwnd: HWND, msg: u32, w: usize, l: isize) -> isize;
        fn DestroyWindow(hwnd: HWND) -> i32;
        fn SetProcessDpiAwarenessContext(value: isize) -> i32;
        fn EnumDisplayMonitors(
            dc: isize,
            clip: *const Rect,
            callback: Option<
                unsafe extern "system" fn(HMONITOR, isize, *mut Rect, isize) -> i32,
            >,
            data: isize,
        ) -> i32;
        fn GetMonitorInfoW(monitor: HMONITOR, info: *mut MonitorInfo) -> i32;
        fn SetForegroundWindow(hwnd: HWND) -> i32;
        fn GetForegroundWindow() -> HWND;
        fn GetDpiForWindow(hwnd: HWND) -> u32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> HINSTANCE;
        fn GetCurrentProcessId() -> u32;
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        w: usize,
        l: isize,
    ) -> isize {
        unsafe { DefWindowProcW(hwnd, msg, w, l) }
    }

    // --- options ----------------------------------------------------------

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Kind {
        Normal,
        Maximized,
        Fullscreen,
        NearFullscreen,
        Minimized,
    }

    impl Kind {
        fn parse(text: &str) -> Option<Self> {
            Some(match text {
                "normal" => Self::Normal,
                "maximized" => Self::Maximized,
                "fullscreen" => Self::Fullscreen,
                "near-fullscreen" => Self::NearFullscreen,
                "minimized" => Self::Minimized,
                _ => return None,
            })
        }

        fn name(self) -> &'static str {
            match self {
                Self::Normal => "normal",
                Self::Maximized => "maximized",
                Self::Fullscreen => "fullscreen",
                Self::NearFullscreen => "near-fullscreen",
                Self::Minimized => "minimized",
            }
        }
    }

    struct Options {
        kind: Kind,
        monitor_index: usize,
        inset: i32,
        dpi_aware: bool,
        hold_ms: u64,
        try_foreground: bool,
    }

    fn parse_options() -> Result<Options, String> {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let mut options = Options {
            kind: Kind::Normal,
            monitor_index: 0,
            inset: 12,
            dpi_aware: true,
            hold_ms: 0,
            try_foreground: false,
        };
        let mut index = 0;
        while index < args.len() {
            let argument = args[index].as_str();
            let mut next = || -> Result<String, String> {
                index += 1;
                args.get(index)
                    .cloned()
                    .ok_or_else(|| format!("{argument} needs a value"))
            };
            match argument {
                "--kind" => {
                    let value = next()?;
                    options.kind =
                        Kind::parse(&value).ok_or_else(|| format!("unknown kind {value}"))?;
                }
                "--monitor" => options.monitor_index = next()?.parse().map_err(|_| "bad index")?,
                "--inset" => options.inset = next()?.parse().map_err(|_| "bad inset")?,
                "--hold" => options.hold_ms = next()?.parse().map_err(|_| "bad hold")?,
                "--dpi" => match next()?.as_str() {
                    "unaware" => options.dpi_aware = false,
                    "permonitor" | "aware" => options.dpi_aware = true,
                    other => return Err(format!("unknown dpi mode {other}")),
                },
                "--try-foreground" => options.try_foreground = true,
                "--help" => return Err("help".to_string()),
                other => return Err(format!("unknown argument {other}")),
            }
            index += 1;
        }
        Ok(options)
    }

    // --- monitors ---------------------------------------------------------

    unsafe extern "system" fn monitor_callback(
        monitor: HMONITOR,
        _dc: isize,
        _rect: *mut Rect,
        data: isize,
    ) -> i32 {
        let collected = unsafe { &mut *(data as *mut Vec<(HMONITOR, Rect)>) };
        let mut info = MonitorInfo {
            cb_size: std::mem::size_of::<MonitorInfo>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(monitor, &mut info) } != 0 {
            collected.push((monitor, info.rc_monitor));
        }
        1
    }

    fn monitors() -> Vec<(HMONITOR, Rect)> {
        let mut collected: Vec<(HMONITOR, Rect)> = Vec::new();
        let data = (&mut collected) as *mut Vec<(HMONITOR, Rect)> as isize;
        unsafe {
            EnumDisplayMonitors(0, std::ptr::null(), Some(monitor_callback), data);
        }
        // Left-to-right order makes `--monitor 0` the leftmost display, which is
        // stable regardless of which one Windows calls primary.
        collected.sort_by_key(|(_, rect)| (rect.left, rect.top));
        collected
    }

    fn to_wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn pump_for(duration: Duration) {
        let deadline = Instant::now() + duration;
        loop {
            let mut msg = Msg::default();
            while unsafe { PeekMessageW(&mut msg, 0, 0, 0, PM_REMOVE) } != 0 {
                unsafe {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            if Instant::now() >= deadline {
                return;
            }
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    pub fn run() {
        let options = match parse_options() {
            Ok(options) => options,
            Err(message) if message == "help" => {
                println!(
                    "usage: fixture_window --kind normal|maximized|fullscreen|near-fullscreen|minimized\n\
                     \x20      [--monitor N] [--inset PX] [--dpi unaware|permonitor] [--hold MS] [--try-foreground]"
                );
                return;
            }
            Err(message) => {
                eprintln!("{message}");
                std::process::exit(2);
            }
        };

        // DPI awareness has to be set before any window exists, otherwise the
        // window is created in a virtualised coordinate space.
        unsafe {
            if options.dpi_aware {
                SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            } else {
                SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_UNAWARE);
            }
        }

        std::thread::spawn(|| {}); // keep the runtime quiet on some shells

        let monitors = monitors();        if monitors.is_empty() {
            eprintln!("no monitors");
            std::process::exit(3);
        }
        let index = options.monitor_index.min(monitors.len() - 1);
        let target = monitors[index].1;

        let class_name = to_wide("UsagiContextFixture");
        let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
        let class = WndClassW {
            style: 0,
            lpfn_wnd_proc: Some(wnd_proc),
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance: instance,
            h_icon: 0,
            h_cursor: 0,
            hbr_background: 0,
            lpsz_menu_name: std::ptr::null(),
            lpsz_class_name: class_name.as_ptr(),
        };
        unsafe { RegisterClassW(&class) };

        let title = to_wide("fixture");
        let (style, x, y, width, height) = match options.kind {
            Kind::Normal | Kind::Maximized | Kind::Minimized => (
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                target.left + 80,
                target.top + 80,
                800,
                600,
            ),
            Kind::Fullscreen => (
                WS_POPUP | WS_VISIBLE,
                target.left,
                target.top,
                target.right - target.left,
                target.bottom - target.top,
            ),
            Kind::NearFullscreen => {
                let inset = options.inset.max(1);
                (
                    WS_POPUP | WS_VISIBLE,
                    target.left,
                    target.top,
                    (target.right - target.left) - inset,
                    (target.bottom - target.top) - inset,
                )
            }
        };

        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class_name.as_ptr(),
                title.as_ptr(),
                style,
                x,
                y,
                width,
                height,
                0,
                0,
                instance,
                CW_USEDEFAULT as isize,
            )
        };
        if hwnd == 0 {
            eprintln!("CreateWindowExW failed");
            std::process::exit(4);
        }

        match options.kind {
            Kind::Maximized => unsafe {
                ShowWindow(hwnd, SW_MAXIMIZE);
            },
            Kind::Minimized => unsafe {
                ShowWindow(hwnd, SW_MINIMIZE);
            },
            _ => unsafe {
                ShowWindow(hwnd, SW_SHOW);
            },
        }
        unsafe { UpdateWindow(hwnd) };
        pump_for(Duration::from_millis(160));

        let mut foreground_attempt = false;
        if options.try_foreground {
            foreground_attempt = unsafe { SetForegroundWindow(hwnd) } != 0;
            pump_for(Duration::from_millis(120));
        }

        report(options.kind, hwnd, index, target, options.dpi_aware, foreground_attempt);

        if options.hold_ms > 0 {
            pump_for(Duration::from_millis(options.hold_ms));
        }

        unsafe { DestroyWindow(hwnd) };
    }

    fn report(
        kind: Kind,
        hwnd: HWND,
        monitor_index: usize,
        target: Rect,
        dpi_aware: bool,
        foreground_attempt: bool,
    ) {
        let pid = unsafe { GetCurrentProcessId() };
        let foreground_now = unsafe { GetForegroundWindow() };
        let dpi = unsafe { GetDpiForWindow(hwnd) };

        match window_geometry(hwnd) {
            Some(geometry) => {
                // Classify this window twice: once claiming to be its owner and
                // once pretending to be an unrelated process. That exercises the
                // real self-window branch in the same process that owns the
                // window, with no foreground stealing involved.
                let own = WindowsContextSource::classify_window(hwnd, pid);
                let foreign = WindowsContextSource::classify_window(hwnd, 4);
                println!(
                    "{{\"kind\":\"{}\",\"pid\":{},\"hwnd\":{},\"dpiAwareness\":\"{}\",\"windowDpi\":{},\
\"zoomed\":{},\"minimized\":{},\"frame\":{},\"monitor\":{},\"workArea\":{},\"monitorIndex\":{},\
\"requestedMonitor\":{},\"fullscreen\":{},\"fullscreenIfWorkArea\":{},\
\"foregroundAttempted\":{},\"isForegroundNow\":{},\
\"selfClass\":\"{}\",\"foreignClass\":\"{}\"}}",
                    kind.name(),
                    pid,
                    hwnd,
                    if dpi_aware { "per-monitor-v2" } else { "unaware" },
                    dpi,
                    geometry.zoomed,
                    geometry.minimized,
                    rect_json(geometry.frame),
                    rect_json(geometry.monitor),
                    rect_json(geometry.work_area),
                    monitor_index,
                    rect_json(target),
                    geometry.fullscreen,
                    geometry.fullscreen_if_work_area(),
                    foreground_attempt,
                    foreground_now == hwnd,
                    foreground_name(own.foreground),
                    foreground_name(foreign.foreground),
                );
            }
            None => {
                println!(
                    "{{\"kind\":\"{}\",\"pid\":{},\"hwnd\":{},\"error\":\"window_geometry returned None\"}}",
                    kind.name(),
                    pid,
                    hwnd
                );
            }
        }
    }

    fn foreground_name(foreground: Foreground) -> &'static str {
        match foreground {
            Foreground::Study(_) => "study",
            Foreground::SelfWindow => "self_window",
            Foreground::Other => "other",
            Foreground::Unknown => "unknown",
        }
    }

    fn rect_json(rect: Rect) -> String {
        format!(
            "{{\"left\":{},\"top\":{},\"right\":{},\"bottom\":{},\"width\":{},\"height\":{}}}",
            rect.left,
            rect.top,
            rect.right,
            rect.bottom,
            rect.right - rect.left,
            rect.bottom - rect.top
        )
    }
}
