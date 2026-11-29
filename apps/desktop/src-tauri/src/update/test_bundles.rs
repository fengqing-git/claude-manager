//! Small signed app bundles and a stand-in for `open`, for the update and move tests.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

/// A small signed bundle named `Claude Manager.app` in `folder`.
pub(super) fn bundle(folder: &Path, identifier: &str, version: &str) -> PathBuf {
    let app = folder.join("Claude Manager.app");
    std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
    std::fs::create_dir_all(app.join("Contents/Resources")).unwrap();
    std::fs::write(
        app.join("Contents/Info.plist"),
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>claude-manager</string>
<key>CFBundleIdentifier</key><string>{identifier}</string>
<key>CFBundleShortVersionString</key><string>{version}</string>
<key>CFBundlePackageType</key><string>APPL</string>
</dict></plist>"#
        ),
    )
    .unwrap();
    std::fs::copy("/usr/bin/true", app.join("Contents/MacOS/claude-manager")).unwrap();
    std::fs::write(app.join("Contents/Resources/VERSION"), version).unwrap();
    sign(&app);
    app
}

pub(super) fn sign(app: &Path) {
    run(Command::new("/usr/bin/codesign")
        .args(["--force", "--sign", "-"])
        .arg(app));
}

pub(super) fn zipped(app: &Path, into: &Path) -> PathBuf {
    let zip = into.join("update.zip");
    run(Command::new("/usr/bin/ditto")
        .args(["-c", "-k", "--sequesterRsrc", "--keepParent"])
        .arg(app)
        .arg(&zip));
    zip
}

pub(super) fn run(command: &mut Command) {
    let output = cm_platform::std_child_output(command).unwrap();
    assert!(output.status.success(), "{output:?}");
}

/// An opener script in `folder` that appends what it opened (and that bundle's version) to
/// `opened` and, for a bundle holding `LAUNCHES`, writes the bundle's version to `marker`, as
/// the app does once it runs.
pub(super) fn opener(folder: &Path, opened: &Path, marker: &Path) -> PathBuf {
    let path = folder.join("open.sh");
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\necho \"$1 $(cat \"$1/Contents/Resources/VERSION\")\" >> '{opened}'\nif [ -e \"$1/Contents/Resources/LAUNCHES\" ]; then cat \"$1/Contents/Resources/VERSION\" > '{marker}'; fi\n",
            opened = opened.display(),
            marker = marker.display(),
        ),
    )
    .unwrap();
    run(Command::new("/bin/chmod").arg("755").arg(&path));
    path
}

/// A process that has already ended, for the helper to wait on.
pub(super) fn ended_pid() -> u32 {
    let mut child = Command::new("/usr/bin/true").spawn().unwrap();
    let pid = child.id();
    child.wait().unwrap();
    pid
}

/// Waits until `log` holds `line`, and returns the whole log.
pub(super) fn wait_for_line(log: &Path, line: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let text = std::fs::read_to_string(log).unwrap_or_default();
        if text.contains(line) {
            return text;
        }
        assert!(Instant::now() < deadline, "{text}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Waits until `file` has at least `count` lines, and returns them.
pub(super) fn wait_for_lines(file: &Path, count: usize) -> String {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        if text.lines().count() >= count {
            return text;
        }
        assert!(Instant::now() < deadline, "{text}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The names in `folder`, sorted.
pub(super) fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}
