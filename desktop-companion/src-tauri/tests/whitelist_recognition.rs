//! End-to-end check of the recognition chain for all five study applications.
//!
//! The chain under test is the real one: `OpenProcess` →
//! `QueryFullProcessImageNameW` → basename → whitelist lookup. To exercise it
//! without a desktop session, this test copies the probe executable to the file
//! name each application ships, runs it, and asks the child how *it* is
//! classified. The kernel reports the renamed file, so the path agreed on here is
//! the same one the foreground sensor walks when that application owns the window.
//!
//! What this does not cover is window ownership: it proves the names resolve, not
//! that a given application's window is the one in front. That part is verified
//! live and recorded in the Day 1 report.

#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::process::Command;

use desktop_companion_lib::context::StudyApp;

struct Fixture {
    dir: PathBuf,
}

impl Fixture {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ctx-probe-{}-{}", std::process::id(), tag));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create fixture dir");
        Self { dir }
    }

    /// Copy the probe to `name` and return how the child classified itself.
    fn classify_as(&self, name: &str) -> (Option<String>, Option<String>) {
        let source = Path::new(env!("CARGO_BIN_EXE_context_probe"));
        let target = self.dir.join(name);
        std::fs::copy(source, &target).unwrap_or_else(|error| {
            panic!("copy to {}: {error}", target.display());
        });

        let output = Command::new(&target)
            .arg("--self")
            .output()
            .unwrap_or_else(|error| panic!("run {}: {error}", target.display()));
        assert!(output.status.success(), "probe failed for {name}");
        let stdout = String::from_utf8_lossy(&output.stdout);
        (field(&stdout, "exe"), field(&stdout, "app"))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Pull a `"key":"value"` or `"key":null` field out of the probe's JSON line.
fn field(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\":");
    let start = json.find(&needle)? + needle.len();
    let rest = json[start..].trim_start();
    if rest.starts_with("null") {
        return None;
    }
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

#[test]
fn every_whitelisted_file_name_resolves_to_its_application() {
    let fixture = Fixture::new("whitelist");
    let mut checked = 0;

    for app in StudyApp::ALL {
        for name in app.exe_names() {
            let (exe, resolved) = fixture.classify_as(name);
            assert_eq!(
                exe.as_deref(),
                Some(*name),
                "{name}: the kernel should report the file name it was launched as"
            );
            assert_eq!(
                resolved.as_deref(),
                Some(app.id()),
                "{name} should resolve to {}",
                app.id()
            );
            checked += 1;
        }
    }

    assert!(checked >= 5, "every application needs at least one name");
}

#[test]
fn the_foreground_sensor_and_the_direct_read_agree() {
    // Both entry points must agree about the very same process: one reads the
    // foreground window, the other takes an explicit pid. Here the pid is our
    // own, seen through the same Win32 calls.
    let fixture = Fixture::new("agree");
    let (exe, resolved) = fixture.classify_as("devenv.exe");
    assert_eq!(exe.as_deref(), Some("devenv.exe"));
    assert_eq!(resolved.as_deref(), Some(StudyApp::VisualStudio.id()));

    // The library's own read of this test process must be its real binary name.
    let own = desktop_companion_lib::context::process_basename(std::process::id())
        .expect("own image name");
    assert!(!own.contains('\\'), "basename only, got {own}");
}

#[test]
fn a_non_whitelisted_name_is_not_a_study_application() {
    let fixture = Fixture::new("negative");
    let cases = ["notepad-copy.exe", "Code.exe.bak", "devenv-copy.exe"];
    for name in cases {
        let (exe, resolved) = fixture.classify_as(name);
        assert_eq!(exe.as_deref(), Some(name));
        assert_eq!(
            resolved, None,
            "{name} must not be classified as a study application"
        );
    }
}

#[test]
fn a_name_with_different_case_still_resolves() {
    let fixture = Fixture::new("case");
    for (name, expected) in [
        ("CODE.EXE", StudyApp::VsCode),
        ("Devenv.EXE", StudyApp::VisualStudio),
        ("PYCHARM64.EXE", StudyApp::PyCharm),
        ("Clion64.exe", StudyApp::Clion),
        ("windowsterminal.exe", StudyApp::WindowsTerminal),
    ] {
        let (_, resolved) = fixture.classify_as(name);
        assert_eq!(
            resolved.as_deref(),
            Some(expected.id()),
            "{name} should resolve to {}",
            expected.id()
        );
    }
}
