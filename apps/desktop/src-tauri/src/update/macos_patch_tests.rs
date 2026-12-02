//! Staging an update from a patch to small signed bundles: `macos::stage_patch`.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::super::Staging;
use super::super::macos::stage_patch;
use super::super::test_bundles::{bundle, names, run, sign};

const IDENTIFIER: &str = "dev.zoe.claude-manager.patch-test";

struct Fixture {
    _dir: tempfile::TempDir,
    applications: PathBuf,
    current: PathBuf,
    builds: PathBuf,
    records: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let applications = dir.path().join("Applications");
    let builds = dir.path().join("builds");
    std::fs::create_dir_all(&applications).unwrap();
    std::fs::create_dir_all(&builds).unwrap();
    let current = bundle(&applications, IDENTIFIER, "0.1.0");
    Fixture {
        records: dir.path().join("records"),
        _dir: dir,
        applications,
        current,
        builds,
    }
}

impl Fixture {
    /// A patch from the installed bundle to `app`, made as the release does.
    fn patch_to(&self, app: &Path, version: &str) -> PathBuf {
        let patch = self.builds.join(format!("{version}.cmpatch"));
        let header = cm_patch::Header {
            platform: "macos-arm64".into(),
            from: "0.1.0".into(),
            to: version.into(),
        };
        cm_patch::create(&self.current, app, &header, &patch).unwrap();
        patch
    }

    fn new_bundle(&self, name: &str, version: &str) -> PathBuf {
        let build = self.builds.join(name);
        std::fs::create_dir_all(&build).unwrap();
        let app = bundle(&build, IDENTIFIER, version);
        std::fs::write(app.join("Contents/Resources/NEW"), b"only in the new one").unwrap();
        sign(&app);
        app
    }

    fn stage(
        &self,
        patch: &Path,
        from: &str,
        version: &str,
    ) -> Result<super::super::macos::Prepared, Staging> {
        stage_patch(patch, from, &self.current, version, self.records.clone())
    }

    /// Only the installed app is in the folder: nothing staged was left.
    fn assert_only_the_app(&self) {
        assert_eq!(names(&self.applications), ["Claude Manager.app"]);
    }
}

fn is_patch_failure(staged: Result<super::super::macos::Prepared, Staging>) -> bool {
    matches!(staged, Err(Staging::Patch(error)) if error.code == cm_proto::ErrorCode::UpdateInvalid)
}

#[test]
fn builds_and_checks_the_new_bundle_from_the_installed_one() {
    let fixture = fixture();
    // A file both versions share, so the new bundle takes it from the installed one; an app
    // opened from a download carries quarantine on it, and the new one must not.
    let shared = "Contents/Resources/shared.txt";
    std::fs::write(fixture.current.join(shared), b"the same in both").unwrap();
    sign(&fixture.current);
    let build = fixture.builds.join("good");
    std::fs::create_dir_all(&build).unwrap();
    let app = bundle(&build, IDENTIFIER, "0.2.0");
    std::fs::write(app.join("Contents/Resources/NEW"), b"only in the new one").unwrap();
    std::fs::write(app.join(shared), b"the same in both").unwrap();
    // Read-only parts of the new bundle don't stop the patch or the cleanup.
    let locked = app.join("Contents/Resources/Locked");
    std::fs::create_dir(&locked).unwrap();
    std::fs::write(locked.join("readonly.txt"), b"read only").unwrap();
    let mode = |path: &Path, mode| {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    mode(&locked.join("readonly.txt"), 0o444);
    mode(&locked, 0o555);
    mode(&app.join(shared), 0o444);
    sign(&app);
    let header = cm_patch::Header {
        platform: "macos-arm64".into(),
        from: "0.1.0".into(),
        to: "0.2.0".into(),
    };
    let patch = fixture.builds.join("0.2.0.cmpatch");
    let summary = cm_patch::create(&fixture.current, &app, &header, &patch).unwrap();
    assert!(summary.unchanged >= 1, "{summary:?}");
    run(Command::new("/usr/bin/xattr")
        .args(["-w", "com.apple.quarantine", "0081;6afc0489;Safari;"])
        .arg(fixture.current.join(shared)));
    let prepared = fixture
        .stage(&patch, "0.1.0", "0.2.0")
        .unwrap_or_else(|error| panic!("{:?}", error.into_error()));
    assert_eq!(
        prepared.staged.parent().unwrap().parent().unwrap(),
        fixture.applications
    );
    assert_eq!(
        std::fs::read_to_string(prepared.staged.join("Contents/Resources/VERSION")).unwrap(),
        "0.2.0"
    );
    assert!(prepared.staged.join("Contents/Resources/NEW").is_file());
    assert_eq!(
        std::fs::read(prepared.staged.join(shared)).unwrap(),
        b"the same in both"
    );
    cm_patch::compare(&prepared.staged, &app).unwrap();
    let quarantine = cm_platform::std_child_output(
        Command::new("/usr/bin/xattr")
            .args(["-r", "-p", "com.apple.quarantine"])
            .arg(&prepared.staged),
    )
    .unwrap();
    assert!(
        String::from_utf8_lossy(&quarantine.stdout)
            .trim()
            .is_empty(),
        "{quarantine:?}"
    );
    // The installed bundle is as it was, quarantine and all.
    assert_eq!(
        std::fs::read_to_string(fixture.current.join("Contents/Resources/VERSION")).unwrap(),
        "0.1.0"
    );
    assert!(!fixture.current.join("Contents/Resources/NEW").exists());
    let kept = cm_platform::std_child_output(
        Command::new("/usr/bin/xattr")
            .args(["-p", "com.apple.quarantine"])
            .arg(fixture.current.join(shared)),
    )
    .unwrap();
    assert!(kept.status.success(), "{kept:?}");
    prepared.discard();
    fixture.assert_only_the_app();
    mode(&locked, 0o755);
}

#[test]
fn a_patch_for_another_installed_version_gives_way_to_the_whole_release() {
    let fixture = fixture();
    let app = fixture.new_bundle("good", "0.2.0");
    let patch = fixture.patch_to(&app, "0.2.0");
    assert!(is_patch_failure(fixture.stage(&patch, "0.0.9", "0.2.0")));
    // The version the daemon expects must be the one the patch makes.
    assert!(is_patch_failure(fixture.stage(&patch, "0.1.0", "0.3.0")));
    fixture.assert_only_the_app();
}

#[test]
fn a_changed_installed_app_or_a_broken_patch_gives_way_to_the_whole_release() {
    let fixture = fixture();
    // A file both versions share, so the patch takes it from the installed app.
    let shared = "Contents/Resources/shared.txt";
    std::fs::write(fixture.current.join(shared), b"the same in both").unwrap();
    sign(&fixture.current);
    let app = fixture.new_bundle("good", "0.2.0");
    std::fs::write(app.join(shared), b"the same in both").unwrap();
    sign(&app);
    let patch = fixture.patch_to(&app, "0.2.0");
    let garbage = fixture.builds.join("garbage.cmpatch");
    std::fs::write(&garbage, b"not a tar").unwrap();
    assert!(is_patch_failure(fixture.stage(&garbage, "0.1.0", "0.2.0")));
    std::fs::write(fixture.current.join(shared), b"changed since").unwrap();
    assert!(is_patch_failure(fixture.stage(&patch, "0.1.0", "0.2.0")));
    fixture.assert_only_the_app();
}

#[test]
fn a_patched_bundle_whose_signature_fails_gives_way_to_the_whole_release() {
    let fixture = fixture();
    let app = fixture.new_bundle("tampered", "0.2.0");
    std::fs::write(app.join("Contents/MacOS/claude-manager"), b"#!/bin/sh\n").unwrap();
    let patch = fixture.patch_to(&app, "0.2.0");
    assert!(is_patch_failure(fixture.stage(&patch, "0.1.0", "0.2.0")));
    fixture.assert_only_the_app();
}

#[test]
fn a_folder_that_refuses_changes_is_not_a_patch_failure() {
    let fixture = fixture();
    let app = fixture.new_bundle("good", "0.2.0");
    let patch = fixture.patch_to(&app, "0.2.0");
    let mode = |mode| {
        std::fs::set_permissions(&fixture.applications, std::fs::Permissions::from_mode(mode))
            .unwrap();
    };
    mode(0o555);
    let staged = fixture.stage(&patch, "0.1.0", "0.2.0");
    mode(0o755);
    assert!(
        matches!(&staged, Err(Staging::Other(error)) if error.code == cm_proto::ErrorCode::UpdateLocationReadOnly),
        "{:?}",
        staged.err().map(Staging::into_error)
    );
    fixture.assert_only_the_app();
}
