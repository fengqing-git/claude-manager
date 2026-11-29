//! Runs quarantined probe apps through LaunchServices so macOS really translocates them: asks
//! where one came from, and updates one the way the app does. Needs a logged-in Mac session;
//! the probes show no window or Dock icon (`LSUIElement`), live in temporary folders under
//! /private/tmp, and quit by themselves.
//!
//! `TMPDIR=/private/tmp/cmx cargo test -p cm-desktop update::translocation -- --ignored`

use std::io;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use std::time::{Duration, Instant};

use super::super::location::{Location, refuses_changes};
use super::super::macos::stage;
use super::super::test_bundles::{run, wait_for_line, zipped};
use super::*;

/// Ends the probe when the test does, whatever happens: it quits on `stop`, or is killed by pid.
struct Probe {
    stop: PathBuf,
    pid: Option<u32>,
}

impl Drop for Probe {
    fn drop(&mut self) {
        let _ = std::fs::write(&self.stop, b"");
        if let Some(pid) = self.pid {
            std::thread::sleep(Duration::from_millis(500));
            let _ = cm_platform::std_child_output(Command::new("/bin/kill").arg(pid.to_string()));
        }
    }
}

/// A quarantined app, approved but never moved by Finder, which macOS translocates. Once
/// running it writes its pid and program to `out.txt` in `folder`, then waits for `stop`.
fn probe_app(folder: &Path) -> PathBuf {
    let app = probe_bundle(folder, "Probe.app", "0.0.1", folder, "");
    run(Command::new("/usr/bin/xattr")
        .args(["-w", "com.apple.quarantine", "00c1;6afc0489;Safari;"])
        .arg(&app));
    app
}

/// A signed probe bundle named `name` in `folder`; `launched` is more shell to run once it runs.
fn probe_bundle(folder: &Path, name: &str, version: &str, talk: &Path, launched: &str) -> PathBuf {
    let app = folder.join(name);
    let macos = app.join("Contents/MacOS");
    std::fs::create_dir_all(&macos).unwrap();
    std::fs::write(
        app.join("Contents/Info.plist"),
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>probe</string>
<key>CFBundleIdentifier</key><string>dev.zoe.claude-manager.translocation-probe</string>
<key>CFBundleShortVersionString</key><string>{version}</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>LSUIElement</key><true/>
</dict></plist>"#
        ),
    )
    .unwrap();
    let script = macos.join("probe");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\necho \"$$ $0\" > '{out}'\n{launched}\ni=0\nwhile [ ! -e '{stop}' ] && [ $i -lt 300 ]; do sleep 0.1; i=$((i + 1)); done\n",
            out = talk.join("out.txt").display(),
            stop = talk.join("stop").display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    run(Command::new("/usr/bin/codesign")
        .args(["--force", "--sign", "-"])
        .arg(&app));
    app
}

/// Waits for a probe talking through `talk` to start; returns its pid and bundle.
fn started(talk: &Path) -> (u32, PathBuf) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let text = std::fs::read_to_string(talk.join("out.txt")).unwrap_or_default();
        if let Some((pid, program)) = text
            .strip_suffix('\n')
            .and_then(|line| line.split_once(' '))
        {
            let bundle = Path::new(program).ancestors().nth(3).unwrap().to_owned();
            return (pid.parse().unwrap(), bundle);
        }
        assert!(Instant::now() < deadline, "the probe never started");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
#[ignore = "launches a quarantined app through LaunchServices"]
fn macos_names_the_original_of_a_translocated_app() {
    let dir = tempfile::Builder::new()
        .prefix("cm-translocation-")
        .tempdir_in("/private/tmp")
        .unwrap();
    let app = probe_app(dir.path());
    assert_eq!(translocation(&app), Translocation::None);

    let mut probe = Probe {
        stop: dir.path().join("stop"),
        pid: None,
    };
    run(Command::new("/usr/bin/open").args(["-g", "-j"]).arg(&app));
    let (pid, running) = started(dir.path());
    probe.pid = Some(pid);
    assert_ne!(running, app);
    assert!(
        running.to_string_lossy().contains("/AppTranslocation/"),
        "{running:?}"
    );

    assert_eq!(
        translocation(&running),
        Translocation::Of(Some(app.clone()))
    );
    let location = Location::resolve(running.clone(), translocation(&running));
    assert_eq!(location.bundle, app);
    assert_eq!(location.running, running);
    assert!(location.is_translocated);

    let refused = std::fs::create_dir(running.parent().unwrap().join(".update")).unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::ReadOnlyFilesystem);
    assert!(refuses_changes(&refused));
    std::fs::create_dir(app.parent().unwrap().join(".update")).unwrap();
    drop(probe);
}

#[test]
#[ignore = "launches quarantined apps through LaunchServices"]
fn an_updated_translocated_app_reopens_from_its_original_place_untranslocated() {
    let dir = tempfile::Builder::new()
        .prefix("cm-translocation-")
        .tempdir_in("/private/tmp")
        .unwrap();
    let downloads = dir.path().join("Downloads");
    let old_talk = dir.path().join("old");
    let new_talk = dir.path().join("new");
    let build = dir.path().join("build");
    let records = dir.path().join("records");
    for folder in [&downloads, &old_talk, &new_talk, &build] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let original = probe_bundle(&downloads, "Claude Manager.app", "0.1.0", &old_talk, "");
    run(Command::new("/usr/bin/xattr")
        .args(["-w", "com.apple.quarantine", "00c1;6afc0489;Safari;"])
        .arg(&original));
    let report = format!("printf 0.2.0 > '{}'", records.join("launched").display());
    let newer = probe_bundle(&build, "Claude Manager.app", "0.2.0", &new_talk, &report);
    let zip = zipped(&newer, &build);
    // Even a quarantined download must not make macOS translocate the new app.
    run(Command::new("/usr/bin/xattr")
        .args(["-w", "com.apple.quarantine", "0081;6afc0489;Safari;"])
        .arg(&zip));

    let mut old = Probe {
        stop: old_talk.join("stop"),
        pid: None,
    };
    let mut new = Probe {
        stop: new_talk.join("stop"),
        pid: None,
    };
    run(Command::new("/usr/bin/open")
        .args(["-g", "-j"])
        .arg(&original));
    let (old_pid, running) = started(&old_talk);
    old.pid = Some(old_pid);
    assert!(running.to_string_lossy().contains("/AppTranslocation/"));

    let location = Location::resolve(running.clone(), translocation(&running));
    assert_eq!(location.bundle, original);
    let prepared = stage(&zip, &location.bundle, "0.2.0", records.clone()).unwrap();
    prepared
        .hand_over_with(&[old_pid], std::ffi::OsStr::new("/usr/bin/open"), 20)
        .unwrap();
    drop(old);

    let (new_pid, reopened) = started(&new_talk);
    new.pid = Some(new_pid);
    wait_for_line(&records.join("swap.log"), "the new app runs");
    assert_eq!(
        reopened, original,
        "the new app runs where the old one really was"
    );
    assert_eq!(translocation(&reopened), Translocation::None);
    assert_eq!(
        std::fs::read_dir(&downloads)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect::<Vec<_>>(),
        ["Claude Manager.app"]
    );
    drop(new);
}
