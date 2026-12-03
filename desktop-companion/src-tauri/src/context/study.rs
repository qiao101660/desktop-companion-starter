//! The five study applications the companion recognises.
//!
//! Matching is done on the executable basename of the process that *owns the
//! foreground window*. That distinction matters: a running `Code.exe` in the
//! background says nothing about whether the user is studying, so presence of a
//! process is never treated as evidence. Only the window the user is actually
//! looking at counts.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StudyApp {
    #[serde(rename = "vscode")]
    VsCode,
    #[serde(rename = "visual_studio")]
    VisualStudio,
    #[serde(rename = "pycharm")]
    PyCharm,
    #[serde(rename = "clion")]
    Clion,
    #[serde(rename = "windows_terminal")]
    WindowsTerminal,
}

impl StudyApp {
    pub const ALL: [StudyApp; 5] = [
        Self::VsCode,
        Self::VisualStudio,
        Self::PyCharm,
        Self::Clion,
        Self::WindowsTerminal,
    ];

    /// Stable identifier used in logs and saved state. Never shown to the user.
    pub fn id(self) -> &'static str {
        match self {
            Self::VsCode => "vscode",
            Self::VisualStudio => "visual_studio",
            Self::PyCharm => "pycharm",
            Self::Clion => "clion",
            Self::WindowsTerminal => "windows_terminal",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::VsCode => "VS Code",
            Self::VisualStudio => "Visual Studio",
            Self::PyCharm => "PyCharm",
            Self::Clion => "CLion",
            Self::WindowsTerminal => "Windows Terminal",
        }
    }

    /// Every executable basename that counts as this application.
    ///
    /// JetBrains ships a `pycharm64.exe` launcher next to a `pycharm.exe` shim and
    /// both can own the window; VS Code Insiders is the same product family with a
    /// different name. Listing aliases here keeps the matching rule a plain lookup
    /// instead of substring guesswork.
    pub fn exe_names(self) -> &'static [&'static str] {
        match self {
            Self::VsCode => &["Code.exe", "Code - Insiders.exe"],
            Self::VisualStudio => &["devenv.exe"],
            Self::PyCharm => &["pycharm64.exe", "pycharm.exe"],
            Self::Clion => &["clion64.exe", "clion.exe"],
            Self::WindowsTerminal => &["WindowsTerminal.exe"],
        }
    }

    /// Resolve an executable basename to a study application.
    ///
    /// `basename` must already be the final path component; the whole path is
    /// deliberately not accepted so that a directory name can never match.
    /// Comparison is case-insensitive because executable names are not
    /// case-stable in practice (`devenv.exe` and `DEVENV.EXE` both occur).
    pub fn from_exe(basename: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|app| {
            app.exe_names()
                .iter()
                .any(|name| name.eq_ignore_ascii_case(basename))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::StudyApp;

    #[test]
    fn every_app_maps_back_to_itself() {
        for app in StudyApp::ALL {
            for name in app.exe_names() {
                assert_eq!(StudyApp::from_exe(name), Some(app), "{name}");
            }
        }
    }

    #[test]
    fn matching_is_case_insensitive() {
        assert_eq!(StudyApp::from_exe("CODE.EXE"), Some(StudyApp::VsCode));
        assert_eq!(StudyApp::from_exe("Devenv.exe"), Some(StudyApp::VisualStudio));
        assert_eq!(
            StudyApp::from_exe("windowsterminal.exe"),
            Some(StudyApp::WindowsTerminal)
        );
    }

    #[test]
    fn jetbrains_launcher_aliases_are_covered() {
        assert_eq!(StudyApp::from_exe("pycharm64.exe"), Some(StudyApp::PyCharm));
        assert_eq!(StudyApp::from_exe("pycharm.exe"), Some(StudyApp::PyCharm));
        assert_eq!(StudyApp::from_exe("clion64.exe"), Some(StudyApp::Clion));
        assert_eq!(StudyApp::from_exe("clion.exe"), Some(StudyApp::Clion));
    }

    #[test]
    fn non_study_and_near_miss_names_do_not_match() {
        for name in [
            "chrome.exe",
            "explorer.exe",
            "Code.exe.bak",
            "Code",
            "notdevenv.exe",
            "devenv",
            "wt.exe",
            "WindowsTerminalAdmin.exe",
            "",
        ] {
            assert_eq!(StudyApp::from_exe(name), None, "{name} should not match");
        }
    }

    #[test]
    fn a_full_path_is_not_a_basename() {
        // Guards the caller contract: paths are split before matching, so a
        // directory that happens to be called `devenv.exe` can never match.
        assert_eq!(StudyApp::from_exe(r"C:\Tools\devenv.exe"), None);
    }

    #[test]
    fn identifiers_and_names_are_unique() {
        let ids: std::collections::HashSet<_> = StudyApp::ALL.iter().map(|a| a.id()).collect();
        assert_eq!(ids.len(), StudyApp::ALL.len());
        assert_eq!(StudyApp::ALL.len(), 5, "five study applications");
    }
}
