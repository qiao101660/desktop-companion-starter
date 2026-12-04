//! Day 6 exit and recovery behaviour that does not need a window.
//!
//! The checkpoint file is exercised through the real `AwarenessState::production`
//! path, so the test covers the same startup code the app uses rather than a
//! private helper.

use desktop_companion_lib::context::{default_history_path, StudyHistory};

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "usagi-day6-{tag}-{}-{:?}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn write_checkpoint(dir: &std::path::Path, focus_ms: u64, saved_at_ms: i64) {
    let checkpoint = serde_json::json!({
        "roundId": "round-3",
        "startedAtMs": saved_at_ms - focus_ms as i64,
        "focusMs": focus_ms,
        "application": "vscode",
        "localDay": "2026-12-04",
        "savedAtMs": saved_at_ms
    });
    std::fs::write(
        dir.join("active-round.json"),
        serde_json::to_vec_pretty(&checkpoint).unwrap(),
    )
    .unwrap();
}

#[test]
fn a_checkpoint_becomes_one_interrupted_round_and_is_consumed() {
    let dir = temp_dir("recover");
    write_checkpoint(&dir, 12 * 60_000, now_ms());

    let first = desktop_companion_lib::context::AwarenessState::production(&dir);
    first.close_history();
    drop(first);

    let history = StudyHistory::open(default_history_path(&dir)).unwrap();
    let rounds = history.all_rounds().unwrap();
    assert_eq!(rounds.len(), 1, "the checkpoint should be one round");
    assert_eq!(rounds[0].completed_reason, "interrupted");
    assert_eq!(rounds[0].focus_duration_ms, 12 * 60_000);
    drop(history);

    // A second launch must not replay the same file.
    assert!(!dir.join("active-round.json").exists());
    let second = desktop_companion_lib::context::AwarenessState::production(&dir);
    second.close_history();
    drop(second);
    let history = StudyHistory::open(default_history_path(&dir)).unwrap();
    assert_eq!(history.all_rounds().unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_short_or_stale_checkpoint_is_ignored() {
    let dir = temp_dir("stale");
    // Below the 30 s floor: a killed acceptance run must not create study time.
    write_checkpoint(&dir, 5_000, now_ms());
    let state = desktop_companion_lib::context::AwarenessState::production(&dir);
    state.close_history();
    drop(state);
    let history = StudyHistory::open(default_history_path(&dir)).unwrap();
    assert!(history.all_rounds().unwrap().is_empty());
    drop(history);

    // Older than a day: the round belongs to a session nobody can reconstruct.
    write_checkpoint(&dir, 12 * 60_000, now_ms() - 48 * 60 * 60 * 1000);
    let state = desktop_companion_lib::context::AwarenessState::production(&dir);
    state.close_history();
    drop(state);
    let history = StudyHistory::open(default_history_path(&dir)).unwrap();
    assert!(history.all_rounds().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn closing_the_history_twice_is_safe_and_leaves_a_readable_database() {
    let dir = temp_dir("close");
    let state = desktop_companion_lib::context::AwarenessState::production(&dir);
    state.close_history();
    state.close_history();
    state.shutdown();
    let history = StudyHistory::open(default_history_path(&dir)).unwrap();
    assert_eq!(history.count().unwrap(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_window_state_file_is_advisory_for_the_real_data_directory() {
    let dir = temp_dir("window");
    let store = desktop_companion_lib::window_state::WindowStore::in_dir(&dir);
    let mut state = store.load();
    state.x = Some(640);
    state.y = Some(360);
    state.mode = desktop_companion_lib::window_state::WindowMode::Study;
    store.save(&state).unwrap();
    assert_eq!(store.load(), state);
    let _ = std::fs::remove_dir_all(&dir);
}
