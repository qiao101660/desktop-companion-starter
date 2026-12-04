//! The Tauri command surface.
//!
//! ## Shape
//!
//! Every command returns [`CommandOutcome`] rather than a bare snapshot or a
//! `Result`: the panel always needs the current state *and* whether its action
//! was accepted. Returning only an error would force the panel to re-fetch after
//! every rejection, which is exactly when it must not look like nothing happened.
//!
//! Every command is a thin wrapper. The rules live in [`AwarenessState`], so a
//! test can exercise them without a Tauri runtime, and a future IPC transport
//! (a local socket, a CLI harness) reuses them unchanged.
//!
//! ## Threading
//!
//! Commands run on Tauri's IPC thread. They take a lock briefly and push a value
//! onto the sampler's queue; none of them waits for the sampler, and none does
//! IO under a lock that the sampler also takes (§6.3 of the plan). The one
//! exception is `set_config`, which writes a small JSON file before applying —
//! deliberate, so a config that cannot be saved is not applied.
//!
//! ## What the frontend cannot do
//!
//! It cannot read the tracker, only a snapshot; it cannot write a focus total;
//! it cannot ask for a round to be marked complete other than by asking the
//! tracker to end it. The command list is the whole vocabulary.

use std::sync::Arc;

use tauri::{AppHandle, Emitter, Manager, State};

use crate::context::awareness::{AwarenessState, UiCommand};
use crate::context::ipc::{
    AwarenessConfig, CommandError, CommandOutcome, CompanionCue, ContextSnapshot,
};
use crate::context::StudyApp;

/// Event names, kept in one place so the TypeScript and the Rust agree.
pub const EVENT_STATE: &str = "awareness:state";
pub const EVENT_CUE: &str = "awareness:cue";

/// The managed handle. A thin wrapper so `State<T>` has one concrete type to
/// resolve, and so the app handle can be reached from inside a command without
/// threading it through every call.
pub struct ManagedAwareness {
    pub state: Arc<AwarenessState>,
    /// Where the panel lives. Kept so a command can emit the snapshot it just
    /// produced without the caller passing the window in.
    pub app: AppHandle,
}

impl ManagedAwareness {
    pub fn new(app: AppHandle, state: Arc<AwarenessState>) -> Self {
        Self { app, state }
    }

    /// Publish a snapshot and any cues that came with it.
    ///
    /// Called after every command so the panel's own action is reflected even if
    /// the sampler has not ticked yet, and after every sampler tick through the
    /// observer installed in [`start_awareness`].
    fn emit(&self, snapshot: &ContextSnapshot, cues: &[CompanionCue]) {
        let _ = self.app.emit(EVENT_STATE, snapshot);
        for cue in cues {
            let _ = self.app.emit(EVENT_CUE, cue);
        }
    }
}

// --- configuration ----------------------------------------------------------

/// Read the current settings.
#[tauri::command]
pub fn awareness_get_config(managed: State<'_, ManagedAwareness>) -> AwarenessConfig {
    managed.state.config()
}

/// Validate, save and apply settings.
///
/// The WebView's values are not trusted: `AwarenessConfig::validate` runs here,
/// and a rejected config comes back with the offending field named.
#[tauri::command]
pub fn awareness_set_config(
    managed: State<'_, ManagedAwareness>,
    config: AwarenessConfig,
) -> CommandOutcome {
    let outcome = managed.state.send(UiCommand::SetConfig(config));
    managed.emit(&outcome.snapshot, &[]);
    outcome
}

// --- state ------------------------------------------------------------------

/// The current state, for initialising or re-synchronising the panel.
#[tauri::command]
pub fn awareness_get_snapshot(managed: State<'_, ManagedAwareness>) -> ContextSnapshot {
    let mut snapshot = managed.state.snapshot();
    let (health, code) = managed.state.health();
    snapshot.health = health.as_str().to_string();
    snapshot.health_code = code;
    snapshot.stream_id = managed.state.stream_id().to_string();
    snapshot
}

/// Take any cues the panel has not been told about.
///
/// Normally cues arrive pushed. This exists for the case where the panel loaded
/// after a reminder fired, and so that a reload cannot miss one: the snapshot
/// carries the pending reminder, and this drains whatever is left so the two
/// cannot disagree.
#[tauri::command]
pub fn awareness_take_cues(managed: State<'_, ManagedAwareness>) -> Vec<CompanionCue> {
    managed.state.take_cues()
}

// --- round control ----------------------------------------------------------

#[tauri::command]
pub fn awareness_start_round(managed: State<'_, ManagedAwareness>) -> CommandOutcome {
    finish(managed, UiCommand::StartRound)
}

#[tauri::command]
pub fn awareness_pause(managed: State<'_, ManagedAwareness>) -> CommandOutcome {
    finish(managed, UiCommand::Pause)
}

#[tauri::command]
pub fn awareness_resume(managed: State<'_, ManagedAwareness>) -> CommandOutcome {
    finish(managed, UiCommand::Resume)
}

/// End a round.
///
/// `round_id` is accepted so a stale panel button cannot end a round it is not
/// looking at: a mismatch is rejected rather than applied to the wrong round.
#[tauri::command]
pub fn awareness_finish_round(
    managed: State<'_, ManagedAwareness>,
    round_id: Option<String>,
) -> CommandOutcome {
    if let Some(expected) = round_id {
        let current = managed.state.snapshot().timer.round_id;
        if current.as_deref() != Some(expected.as_str()) {
            return CommandOutcome {
                ok: false,
                snapshot: managed.state.snapshot(),
                error: Some(CommandError::new(
                    "stale_round",
                    "这一轮已经结束了",
                )),
            };
        }
    }
    finish(managed, UiCommand::FinishRound)
}

#[tauri::command]
pub fn awareness_accept_break(managed: State<'_, ManagedAwareness>) -> CommandOutcome {
    finish(managed, UiCommand::AcceptBreak)
}

#[tauri::command]
pub fn awareness_snooze_break(managed: State<'_, ManagedAwareness>) -> CommandOutcome {
    finish(managed, UiCommand::SnoozeBreak)
}

#[tauri::command]
pub fn awareness_dismiss_break(managed: State<'_, ManagedAwareness>) -> CommandOutcome {
    finish(managed, UiCommand::DismissBreak)
}

#[tauri::command]
pub fn awareness_skip_break(managed: State<'_, ManagedAwareness>) -> CommandOutcome {
    finish(managed, UiCommand::SkipBreak)
}

/// Debug-only shortcut for the native IPC acceptance run.
///
/// It still travels through the same command queue and tracker, and the
/// reminder is raised by `maybe_raise_reminder`; only the 45-minute wait is
/// skipped. Release builds return an error and cannot move a round.
#[tauri::command]
pub fn awareness_debug_force_break_due(
    managed: State<'_, ManagedAwareness>,
) -> CommandOutcome {
    if !cfg!(debug_assertions) {
        return CommandOutcome {
            ok: false,
            snapshot: managed.state.snapshot(),
            error: Some(CommandError::new(
                "debug_only",
                "调试命令只在开发构建中可用",
            )),
        };
    }
    finish(managed, UiCommand::DebugForceBreakDue)
}

// --- history ----------------------------------------------------------------

/// Clear the stored rounds. `confirm` must be true; the panel asks first.
#[tauri::command]
pub fn awareness_clear_history(
    managed: State<'_, ManagedAwareness>,
    confirm: bool,
) -> CommandOutcome {
    finish(managed, UiCommand::ClearHistory { confirm })
}

/// Everything the settings page needs about the whitelist.
///
/// Sent from Rust rather than hard-coded in TypeScript so the display names and
/// the ids cannot drift: the config stores ids, and this is the only mapping.
#[tauri::command]
pub fn awareness_study_apps() -> Vec<StudyAppInfo> {
    StudyApp::ALL
        .iter()
        .map(|app| StudyAppInfo {
            id: app.id().to_string(),
            display_name: app.display_name().to_string(),
            exe_names: app.exe_names().iter().map(|name| name.to_string()).collect(),
        })
        .collect()
}

/// One whitelist entry, for the settings page.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StudyAppInfo {
    pub id: String,
    pub display_name: String,
    pub exe_names: Vec<String>,
}

/// Run a command and publish the result.
fn finish(managed: State<'_, ManagedAwareness>, command: UiCommand) -> CommandOutcome {
    let outcome = managed.state.send(command);
    let cues = managed.state.take_cues();
    managed.emit(&outcome.snapshot, &cues);
    outcome
}

/// Start the backend and wire the push path.
///
/// Called once from `setup`. The observer installed here is what makes the panel
/// live: every sampler tick publishes a snapshot and any cue it raised.
#[cfg(windows)]
pub fn start_awareness(app: &AppHandle) -> Arc<AwarenessState> {
    // The native acceptance run points this at a temporary directory so it never
    // touches the user's real settings or study history. Passed on the command
    // line rather than the environment, which some launchers do not forward.
    // Normal launches keep using Tauri's app-data directory.
    let data_dir = resolve_data_dir(app);
    let state = Arc::new(AwarenessState::production(&data_dir));

    let sink = state.clone();
    let handle = app.clone();
    state.set_observer(Box::new(move |service_snapshot| {
        // Rebuild the published snapshot from the state so the panel sees the
        // same shape whichever path produced it, then push it. The state's own
        // counters were already bumped inside the sampler.
        let cues = sink.take_cues();
        let mut snapshot = sink.snapshot();
        let (health, code) = sink.health();
        snapshot.health = health.as_str().to_string();
        snapshot.health_code = code;
        snapshot.stream_id = sink.stream_id().to_string();
        let _ = service_snapshot;
        let _ = handle.emit(EVENT_STATE, &snapshot);
        for cue in cues {
            let _ = handle.emit(EVENT_CUE, &cue);
        }
    }));

    state.ensure_started();
    state
}

/// Where settings, history, the active-round checkpoint and the window state live.
///
/// Resolved once per launch from `--data-dir`, then `USAGI_DATA_DIR`, then Tauri's
/// app-data directory. Shared so the window and the sampler cannot end up in two
/// different directories.
pub fn resolve_data_dir(app: &AppHandle) -> std::path::PathBuf {
    std::env::args()
        .skip(1)
        .find_map(|arg| arg.strip_prefix("--data-dir=").map(std::path::PathBuf::from))
        .or_else(|| std::env::var_os("USAGI_DATA_DIR").map(std::path::PathBuf::from))
        .unwrap_or_else(|| {
            app.path()
                .app_data_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("usagi-companion"))
        })
}

/// Start with an injected source. Used by the native harness and the tests.
pub fn start_awareness_with(
    app: &AppHandle,
    state: Arc<AwarenessState>,
    source: Box<dyn crate::context::ContextSource + Send>,
) -> Arc<AwarenessState> {
    let sink = state.clone();
    let handle = app.clone();
    state.set_observer(Box::new(move |_service_snapshot| {
        let cues = sink.take_cues();
        let mut snapshot = sink.snapshot();
        let (health, code) = sink.health();
        snapshot.health = health.as_str().to_string();
        snapshot.health_code = code;
        snapshot.stream_id = sink.stream_id().to_string();
        let _ = handle.emit(EVENT_STATE, &snapshot);
        for cue in cues {
            let _ = handle.emit(EVENT_CUE, &cue);
        }
    }));
    state.ensure_started_with(source);
    state
}
