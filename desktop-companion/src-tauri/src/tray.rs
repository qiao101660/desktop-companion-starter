//! The notification-area menu.
//!
//! The tray is the only control surface that survives the window being hidden,
//! so it owns the two states that would otherwise be a trap: pause (the
//! character stops being proactive but the timer keeps running) and click-through
//! (the window stops receiving input, and only this menu can undo it).

use tauri::menu::{CheckMenuItem, CheckMenuItemBuilder, MenuBuilder, MenuItemBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

use crate::window_runtime::{self, WindowRuntime};

pub const MENU_SHOW: &str = "tray.show";
pub const MENU_HIDE: &str = "tray.hide";
pub const MENU_PAUSE: &str = "tray.pause";
pub const MENU_CLICK_THROUGH: &str = "tray.click_through";
pub const MENU_PIXEL_CLICK_THROUGH: &str = "tray.pixel_click_through";
pub const MENU_STUDY: &str = "tray.study";
pub const MENU_QUIT: &str = "tray.quit";

pub struct TrayHandles {
    pause: CheckMenuItem<tauri::Wry>,
    click_through: CheckMenuItem<tauri::Wry>,
    pixel_click_through: CheckMenuItem<tauri::Wry>,
}

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItemBuilder::with_id(MENU_SHOW, "显示乌萨奇").build(app)?;
    let hide = MenuItemBuilder::with_id(MENU_HIDE, "隐藏到托盘").build(app)?;
    let pause = CheckMenuItemBuilder::with_id(MENU_PAUSE, "暂停主动陪伴")
        .checked(false)
        .build(app)?;
    let click_through = CheckMenuItemBuilder::with_id(MENU_CLICK_THROUGH, "点击穿透")
        .checked(false)
        .build(app)?;
    let pixel_click_through =
        CheckMenuItemBuilder::with_id(MENU_PIXEL_CLICK_THROUGH, "透明区域穿透（角色可点）")
            .checked(false)
            .build(app)?;
    let study = MenuItemBuilder::with_id(MENU_STUDY, "打开学习面板").build(app)?;
    let quit = MenuItemBuilder::with_id(MENU_QUIT, "退出").build(app)?;

    let menu = MenuBuilder::new(app)
        .items(&[&show, &hide])
        .separator()
        .items(&[&pause, &click_through, &pixel_click_through, &study])
        .separator()
        .items(&[&quit])
        .build()?;

    let mut builder = TrayIconBuilder::with_id("usagi")
        .menu(&menu)
        .tooltip("乌萨奇 · Desktop Companion")
        .show_menu_on_left_click(false);
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    builder
        .on_menu_event(|app, event| handle_menu(app, event.id.as_ref()))
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                window_runtime::show_main(tray.app_handle());
            }
        })
        .build(app)?;

    app.manage(TrayHandles {
        pause,
        click_through,
        pixel_click_through,
    });
    Ok(())
}

/// Keep the check marks and the pause label in step with the real state.
pub fn sync_menu(app: &AppHandle) -> tauri::Result<()> {
    let Some(handles) = app.try_state::<TrayHandles>() else {
        return Ok(());
    };
    let runtime = app.state::<WindowRuntime>();
    let paused = runtime.paused();
    let status = window_runtime::status(app);
    handles.pause.set_checked(paused)?;
    handles.pause.set_text(if paused {
        "恢复主动陪伴"
    } else {
        "暂停主动陪伴"
    })?;
    handles.click_through.set_checked(status.click_through)?;
    handles
        .pixel_click_through
        .set_checked(status.pixel_click_through)?;
    Ok(())
}

pub fn handle_menu(app: &AppHandle, id: &str) {
    match id {
        MENU_SHOW => window_runtime::show_main(app),
        MENU_HIDE => window_runtime::hide_main(app),
        MENU_PAUSE => {
            let runtime = app.state::<WindowRuntime>();
            let next = !runtime.paused();
            window_runtime::set_paused(app, next);
        }
        MENU_CLICK_THROUGH => {
            let enabled = !window_runtime::status(app).click_through;
            let _ = window_runtime::set_click_through(app, enabled);
        }
        MENU_PIXEL_CLICK_THROUGH => {
            let enabled = !window_runtime::status(app).pixel_click_through;
            let _ = window_runtime::set_pixel_click_through(app, enabled);
        }
        MENU_STUDY => window_runtime::open_study(app),
        MENU_QUIT => crate::lifecycle::request_quit(app),
        _ => {}
    }
}
