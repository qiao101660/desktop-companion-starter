pub mod awareness_commands;
pub mod context;


use tauri::Manager;

use awareness_commands::ManagedAwareness;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            // The backend starts here rather than on the first command: the panel
            // may never be opened, and the timer must run anyway. A failure to
            // start is not fatal — the panel then reports `warming_up` rather
            // than the window failing to appear.
            #[cfg(windows)]
            {
                let handle = app.handle().clone();
                let state = awareness_commands::start_awareness(&handle);
                let mut snapshot = state.snapshot();
                let (health, code) = state.health();
                snapshot.health = health.as_str().to_string();
                snapshot.health_code = code;
                snapshot.stream_id = state.stream_id().to_string();
                app.manage(ManagedAwareness::new(handle.clone(), state));
                let _ = snapshot;
            }
            #[cfg(not(windows))]
            {
                // Off Windows there is no sensor. The state still exists so the
                // commands resolve and the panel can show "sensing unavailable";
                // it never starts a sampler.
                let handle = app.handle().clone();
                let state = Arc::new(context::AwarenessState::with_stores(
                    context::SettingsStore::in_dir(std::env::temp_dir().join("usagi-companion")),
                    context::ipc::AwarenessConfig::default(),
                    context::LoadOutcome::Defaults,
                    &std::env::temp_dir().join("usagi-companion"),
                ));
                app.manage(ManagedAwareness::new(handle, state));
            }
            let _ = app.get_webview_window("main");
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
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
            awareness_commands::awareness_clear_history,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Desktop Companion");
}
