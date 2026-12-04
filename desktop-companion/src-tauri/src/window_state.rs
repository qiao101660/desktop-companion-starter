//! Where the window is, how big it is, and what it is doing.
//!
//! Only the position is persisted. The size follows from the mode: a pet
//! window is 200×324 and a study window is 420×680, both in logical pixels, so
//! a DPI change cannot leave a window at a stale physical size. The pure
//! helpers at the bottom are unit-tested without a desktop session.
//!
//! The file lives next to `settings.json` and `study.sqlite3`, is written with
//! the same temp-file-then-rename dance as the settings store, and is treated as
//! advisory: a corrupt or half-written file falls back to the defaults instead
//! of stopping the app.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Logical size of the compact pet window (the V2 Final framing).
pub const PET_WIDTH: f64 = 200.0;
pub const PET_HEIGHT: f64 = 324.0;
/// Logical size of the window while the study drawer is open.
pub const STUDY_WIDTH: f64 = 420.0;
pub const STUDY_HEIGHT: f64 = 680.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowMode {
    #[default]
    Pet,
    Study,
}

impl WindowMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pet => "pet",
            Self::Study => "study",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "pet" => Some(Self::Pet),
            "study" => Some(Self::Study),
            _ => None,
        }
    }

    /// Logical inner size for this mode.
    pub fn logical_size(self) -> (f64, f64) {
        match self {
            Self::Pet => (PET_WIDTH, PET_HEIGHT),
            Self::Study => (STUDY_WIDTH, STUDY_HEIGHT),
        }
    }
}

/// A monitor's usable rectangle, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkArea {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl WorkArea {
    pub fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

/// Keep a window inside `work`, allowing it to start at the work-area origin
/// when it is larger than the monitor.
pub fn clamp_origin(x: i32, y: i32, width: u32, height: u32, work: WorkArea) -> (i32, i32) {
    let max_x = work.x + (work.width - width as i32).max(0);
    let max_y = work.y + (work.height - height as i32).max(0);
    (x.clamp(work.x, max_x), y.clamp(work.y, max_y))
}

/// Grow or shrink around the bottom-centre, so the character's feet stay put and
/// a mode switch never uncovers the ears or pushes the face off-screen.
pub fn anchored_origin(
    origin_x: i32,
    origin_y: i32,
    old: (u32, u32),
    new: (u32, u32),
) -> (i32, i32) {
    let x = origin_x + (old.0 as i32 - new.0 as i32) / 2;
    let y = origin_y + (old.1 as i32 - new.1 as i32);
    (x, y)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowState {
    /// Physical top-left, when the window has been placed at least once.
    #[serde(default)]
    pub x: Option<i32>,
    #[serde(default)]
    pub y: Option<i32>,
    #[serde(default)]
    pub mode: WindowMode,
    #[serde(default = "default_true")]
    pub always_on_top: bool,
    #[serde(default)]
    pub click_through: bool,
    /// Transparent-area hit testing: the character and chrome stay clickable,
    /// empty pixels go to the window below. Mutually exclusive with
    /// `click_through`.
    #[serde(default)]
    pub pixel_click_through: bool,
}

fn default_true() -> bool {
    true
}

impl Default for WindowState {
    fn default() -> Self {
        Self {
            x: None,
            y: None,
            mode: WindowMode::Pet,
            always_on_top: true,
            click_through: false,
            pixel_click_through: false,
        }
    }
}

impl WindowState {
    pub fn position(&self) -> Option<(i32, i32)> {
        match (self.x, self.y) {
            (Some(x), Some(y)) => Some((x, y)),
            _ => None,
        }
    }
}

/// Reads and writes `window-state.json`. One per process; the mutex lives in the
/// caller because this type only owns the path.
#[derive(Clone, Debug)]
pub struct WindowStore {
    path: PathBuf,
}

impl WindowStore {
    pub fn in_dir(dir: &Path) -> Self {
        Self {
            path: dir.join("window-state.json"),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> WindowState {
        std::fs::read(&self.path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, state: &WindowState) -> std::io::Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        let bytes = serde_json::to_vec_pretty(state)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
        {
            use std::io::Write;
            let mut file = std::fs::File::create(&tmp)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
        }
        std::fs::rename(&tmp, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_keeps_a_small_window_inside_the_monitor() {
        let work = WorkArea::new(0, 0, 1920, 1040);
        assert_eq!(clamp_origin(-50, 2000, 200, 324, work), (0, 716));
        assert_eq!(clamp_origin(300, 300, 200, 324, work), (300, 300));
    }

    #[test]
    fn clamp_pins_an_oversized_window_to_the_origin() {
        let work = WorkArea::new(-1920, 0, 1280, 720);
        assert_eq!(clamp_origin(500, 500, 1600, 900, work), (-1920, 0));
    }

    #[test]
    fn a_mode_switch_keeps_the_bottom_centre_anchored() {
        // 200×324 -> 420×680: half the width moves left, the full height moves up.
        assert_eq!(
            anchored_origin(800, 500, (200, 324), (420, 680)),
            (690, 144)
        );
        assert_eq!(
            anchored_origin(690, 144, (420, 680), (200, 324)),
            (800, 500)
        );
    }

    #[test]
    fn mode_sizes_match_the_design_frames() {
        assert_eq!(WindowMode::Pet.logical_size(), (200.0, 324.0));
        assert_eq!(WindowMode::Study.logical_size(), (420.0, 680.0));
        assert_eq!(WindowMode::parse("study"), Some(WindowMode::Study));
        assert_eq!(WindowMode::parse("nope"), None);
    }

    #[test]
    fn a_state_file_round_trips() {
        let dir = std::env::temp_dir().join(format!("usagi-window-state-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = WindowStore::in_dir(&dir);
        let state = WindowState {
            x: Some(120),
            y: Some(-40),
            mode: WindowMode::Study,
            always_on_top: false,
            click_through: true,
            pixel_click_through: false,
        };
        store.save(&state).unwrap();
        assert_eq!(store.load(), state);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_corrupt_state_file_falls_back_to_defaults() {
        let dir = std::env::temp_dir().join(format!("usagi-window-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("window-state.json"), b"{not json").unwrap();
        assert_eq!(WindowStore::in_dir(&dir).load(), WindowState::default());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
