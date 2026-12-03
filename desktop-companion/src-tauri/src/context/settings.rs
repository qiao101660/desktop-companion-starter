//! Settings that survive a restart.
//!
//! ## Why JSON and not the SQLite database
//!
//! The history database holds a log that only grows; settings are one small
//! document that is rewritten whole. Two different access patterns, and the plan
//! (§5.5) only asks that a reliable store be reused rather than duplicated. A
//! separate `settings.json` is therefore not a second persistence mechanism, it
//! is the same "one file in the app data directory" idea the plan describes, and
//! it keeps the history database free of rows that are not rounds.
//!
//! ## The atomic write
//!
//! Write to `settings.json.tmp`, flush, then rename over the target. On Windows
//! `rename` is atomic within a volume and replaces the destination, so a reader
//! either sees the old document or the new one, never a half-written one. A
//! crash between `write` and `rename` leaves the old document intact and a stray
//! temp file that the next save overwrites.
//!
//! ## Failure is not fatal
//!
//! A missing file means defaults. A corrupt file is moved aside (`settings.bad.json`)
//! and defaults are used — losing preferences is annoying, but starting with a
//! config that cannot be parsed is worse, and silently keeping the corrupt file
//! would make the next save look like it worked when the user's old values were
//! never really applied. The caller learns about it through the returned
//! [`LoadOutcome`] so the panel can say so.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::ipc::AwarenessConfig;

/// What happened when the settings were loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadOutcome {
    /// A saved config was read and validated.
    Loaded,
    /// No file existed; defaults were applied.
    Defaults,
    /// The file existed but could not be used; it was set aside.
    Recovered,
}

impl LoadOutcome {
    pub fn loaded(self) -> bool {
        matches!(self, Self::Loaded)
    }

    /// Whether the user should be told something was wrong.
    pub fn degraded(self) -> bool {
        matches!(self, Self::Recovered)
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Loaded => "settings_loaded",
            Self::Defaults => "settings_defaults",
            Self::Recovered => "settings_recovered",
        }
    }
}

/// The settings file.
#[derive(Debug)]
pub struct SettingsStore {
    path: PathBuf,
}

impl SettingsStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// The default location: `settings.json` next to the history database.
    pub fn in_dir(data_dir: impl AsRef<Path>) -> Self {
        Self::new(data_dir.as_ref().join("settings.json"))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The directory the settings file lives in — which is also the data
    /// directory the round database is opened from. A caller that needs the
    /// latter should ask here rather than re-deriving it.
    pub fn dir(&self) -> &Path {
        self.path.parent().unwrap_or_else(|| Path::new("."))
    }

    /// Read the config, repairing what can be repaired.
    ///
    /// Never fails: a store that cannot be read hands back defaults, because a
    /// companion that refuses to start over an unreadable preference file would
    /// be worse than one that forgets its settings.
    pub fn load(&self) -> (AwarenessConfig, LoadOutcome) {
        let raw = match std::fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return (AwarenessConfig::default(), LoadOutcome::Defaults);
            }
            Err(_) => return (AwarenessConfig::default(), LoadOutcome::Recovered),
        };

        match serde_json::from_str::<AwarenessConfig>(&raw) {
            Ok(config) if config.validate().is_ok() => (config, LoadOutcome::Loaded),
            // Parsed but out of range: keep the file (it may be from a newer
            // build) and clamp nothing silently — a config the user cannot see
            // being changed is worse than a diagnostic.
            Ok(_) | Err(_) => {
                self.set_aside();
                (AwarenessConfig::default(), LoadOutcome::Recovered)
            }
        }
    }

    /// Write the config atomically.
    ///
    /// The caller is expected to have validated it; a config that fails
    /// validation is not written, so a bad document never reaches disk.
    pub fn save(&self, config: &AwarenessConfig) -> Result<(), SaveError> {
        config.validate().map_err(SaveError::Invalid)?;
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|_| SaveError::Io)?;
        }
        let text = serde_json::to_string_pretty(config).map_err(|_| SaveError::Io)?;
        let temp = self.path.with_extension("json.tmp");
        {
            use std::io::Write;
            let mut file = std::fs::File::create(&temp).map_err(|_| SaveError::Io)?;
            file.write_all(text.as_bytes()).map_err(|_| SaveError::Io)?;
            file.flush().map_err(|_| SaveError::Io)?;
            // Durability: without this a power loss can leave a renamed but empty
            // file, which is exactly the case the temp file exists to avoid.
            let _ = file.sync_all();
        }
        std::fs::rename(&temp, &self.path).map_err(|_| SaveError::Io)?;
        Ok(())
    }

    /// Move an unusable file aside instead of deleting it.
    fn set_aside(&self) {
        let backup = self.path.with_extension("bad.json");
        let _ = std::fs::rename(&self.path, backup);
    }
}

/// Why a save failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveError {
    /// The config did not pass validation.
    Invalid(super::ipc::ConfigError),
    /// The file could not be written.
    Io,
}

impl SaveError {
    pub fn code(self) -> &'static str {
        match self {
            Self::Invalid(error) => error.code(),
            Self::Io => "settings_write_failed",
        }
    }
}

/// The wire form actually stored, kept explicit so the on-disk contract is
/// readable in one place even if the IPC type gains a field.
///
/// It is never constructed in a release build: `AwarenessConfig` is what is
/// serialised, and this type exists to *read* the file in a test and to spell
/// the contract out. Hence the targeted `allow` rather than dropping it — the
/// value is the written-down shape, not an instance.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(not(test), allow(dead_code))]
pub struct StoredSettings {
    pub schema_version: u32,
    pub enabled: bool,
    pub focus_minutes: u32,
    pub break_minutes: u32,
    pub idle_minutes: u32,
    pub fullscreen_dnd: bool,
    pub return_greeting: bool,
    pub celebrate_completion: bool,
    pub study_apps: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::StudyApp;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "usagi-settings-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_missing_file_yields_defaults() {
        let dir = temp_dir("missing");
        let store = SettingsStore::in_dir(&dir);
        let (config, outcome) = store.load();
        assert_eq!(config, AwarenessConfig::default());
        assert_eq!(outcome, LoadOutcome::Defaults);
        assert!(!outcome.degraded());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_saved_config_comes_back_unchanged() {
        let dir = temp_dir("roundtrip");
        let store = SettingsStore::in_dir(&dir);
        let config = AwarenessConfig {
            focus_minutes: 30,
            break_minutes: 10,
            idle_minutes: 8,
            fullscreen_dnd: false,
            return_greeting: false,
            celebrate_completion: false,
            study_apps: vec![StudyApp::VsCode, StudyApp::Clion],
            ..AwarenessConfig::default()
        };
        store.save(&config).unwrap();
        let (loaded, outcome) = store.load();
        assert_eq!(loaded, config);
        assert_eq!(outcome, LoadOutcome::Loaded);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_saved_file_is_readable_json() {
        let dir = temp_dir("json");
        let store = SettingsStore::in_dir(&dir);
        store.save(&AwarenessConfig::default()).unwrap();
        let text = std::fs::read_to_string(store.path()).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed["focusMinutes"], 45);
        assert_eq!(parsed["breakMinutes"], 5);
        assert_eq!(parsed["idleMinutes"], 5);
        assert_eq!(parsed["schemaVersion"], 1);
        assert_eq!(parsed["studyApps"].as_array().unwrap().len(), 5);
        // The same file, through the explicit on-disk type: if a future IPC
        // field is added without deciding whether it belongs on disk, this
        // deserialisation is where the decision shows up.
        let stored: StoredSettings = serde_json::from_str(&text).unwrap();
        assert_eq!(stored.schema_version, 1);
        assert_eq!(stored.focus_minutes, 45);
        assert_eq!(stored.break_minutes, 5);
        assert_eq!(stored.idle_minutes, 5);
        assert!(stored.fullscreen_dnd);
        assert!(stored.return_greeting);
        assert!(stored.celebrate_completion);
        assert_eq!(stored.study_apps.len(), 5);
        // No temporary file is left behind after a successful save.
        assert!(!store.path().with_extension("json.tmp").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_corrupt_file_falls_back_and_is_set_aside() {
        let dir = temp_dir("corrupt");
        let store = SettingsStore::in_dir(&dir);
        std::fs::write(store.path(), "{ this is not json").unwrap();
        let (config, outcome) = store.load();
        assert_eq!(config, AwarenessConfig::default());
        assert_eq!(outcome, LoadOutcome::Recovered);
        assert!(outcome.degraded());
        assert!(store.path().with_extension("bad.json").exists(), "the bad file must be kept");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_out_of_range_saved_config_is_recovered_rather_than_used() {
        let dir = temp_dir("range");
        let store = SettingsStore::in_dir(&dir);
        // Parseable, but the focus target is impossible.
        std::fs::write(
            store.path(),
            r#"{"schemaVersion":1,"enabled":true,"focusMinutes":0,"breakMinutes":5,
                "idleMinutes":5,"fullscreenDnd":true,"returnGreeting":true,
                "celebrateCompletion":true,"studyApps":["vscode"]}"#,
        )
        .unwrap();
        let (config, outcome) = store.load();
        assert_eq!(outcome, LoadOutcome::Recovered);
        assert_eq!(config.focus_minutes, 45, "the default is used, not the bad value");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_invalid_config_is_never_written() {
        let dir = temp_dir("invalid");
        let store = SettingsStore::in_dir(&dir);
        let config = AwarenessConfig {
            focus_minutes: 999,
            ..AwarenessConfig::default()
        };
        let error = store.save(&config).unwrap_err();
        assert_eq!(error.code(), "focus_minutes_out_of_range");
        assert!(!store.path().exists(), "nothing must reach disk");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn saving_twice_replaces_rather_than_appends() {
        let dir = temp_dir("replace");
        let store = SettingsStore::in_dir(&dir);
        store.save(&AwarenessConfig::default()).unwrap();
        let second = AwarenessConfig {
            focus_minutes: 25,
            ..AwarenessConfig::default()
        };
        store.save(&second).unwrap();
        assert_eq!(store.load().0.focus_minutes, 25);
        let entries: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(entries.len(), 1, "only one document should exist: {entries:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_study_app_round_trips_through_json() {
        let dir = temp_dir("apps");
        let store = SettingsStore::in_dir(&dir);
        let config = AwarenessConfig::default();
        store.save(&config).unwrap();
        let text = std::fs::read_to_string(store.path()).unwrap();
        for id in ["vscode", "visual_studio", "pycharm", "clion", "windows_terminal"] {
            assert!(text.contains(&format!("\"{id}\"")), "missing {id}: {text}");
        }
        let (loaded, _) = store.load();
        assert_eq!(loaded.study_apps, StudyApp::ALL.to_vec());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
