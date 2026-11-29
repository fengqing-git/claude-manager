use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use std::time::{Duration, Instant};

use super::super::test_bundles::{bundle, ended_pid, run, sign, wait_for_line, zipped};
use super::*;

const IDENTIFIER: &str = "dev.zoe.claude-manager.update-test";

struct Fixture {
    _dir: tempfile::TempDir,
    applications: PathBuf,
    current: PathBuf,
    downloads: PathBuf,
    records: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let applications = dir.path().join("Applications");
    let downloads = dir.path().join("downloads");
    std::fs::create_dir_all(&applications).unwrap();
    std::fs::create_dir_all(&downloads).unwrap();
    let current = bundle(&applications, IDENTIFIER, "0.1.0");
    Fixture {
        records: dir.path().join("records"),
        _dir: dir,
        applications,
        current,
        downloads,
    }
}

fn update_zip(fixture: &Fixture, identifier: &str, version: &str) -> PathBuf {
    let build = fixture
        .downloads
        .join(format!("build-{identifier}-{version}"));
    std::fs::create_dir_all(&build).unwrap();
    let app = bundle(&build, identifier, version);
    zipped(&app, &build)
}

#[test]
fn stages_and_checks_the_new_bundle_next_to_the_old_one() {
    let fixture = fixture();
    let zip = update_zip(&fixture, IDENTIFIER, "0.2.0");
    let prepared = stage(&zip, &fixture.current, "0.2.0", fixture.records.clone()).unwrap();
    assert_eq!(
        prepared.staged.parent().unwrap().parent().unwrap(),
        fixture.applications
    );
    assert_eq!(
        std::fs::read_to_string(prepared.staged.join("Contents/Resources/VERSION")).unwrap(),
        "0.2.0"
    );
    assert_eq!(
        std::fs::read_to_string(fixture.current.join("Contents/Resources/VERSION")).unwrap(),
        "0.1.0"
    );
}

#[test]
fn a_translocated_app_is_updated_where_it_really_is() {
    let fixture = fixture();
    let zip = update_zip(&fixture, IDENTIFIER, "0.2.0");
    let location = Location::resolve(
        PathBuf::from("/private/var/folders/x/T/AppTranslocation/1/d/Claude Manager.app"),
        super::super::translocation::Translocation::Of(Some(fixture.current.clone())),
    );
    let prepared = stage(&zip, &location.bundle, "0.2.0", fixture.records.clone()).unwrap();
    assert_eq!(prepared.current, fixture.current);
    assert_eq!(prepared.fallback, fixture.current);
    assert_eq!(prepared.retire, None);
    assert_eq!(
        prepared.staged.parent().unwrap().parent().unwrap(),
        fixture.applications
    );
    assert_eq!(prepared.backup.parent().unwrap(), fixture.applications);
}

#[test]
fn a_folder_that_refuses_changes_says_so_and_leaves_nothing() {
    let fixture = fixture();
    let zip = update_zip(&fixture, IDENTIFIER, "0.2.0");
    let mode = |mode| {
        std::fs::set_permissions(&fixture.applications, std::fs::Permissions::from_mode(mode))
            .unwrap();
    };
    mode(0o555);
    let error = stage(&zip, &fixture.current, "0.2.0", fixture.records.clone()).unwrap_err();
    mode(0o755);
    assert_eq!(
        error.code,
        cm_proto::ErrorCode::UpdateLocationReadOnly,
        "{error:?}"
    );
    assert_eq!(error.param("path"), fixture.current.to_str());
    assert!(error.param("detail").is_none());
    assert_eq!(
        std::fs::read_dir(&fixture.applications).unwrap().count(),
        1,
        "only the app"
    );
}

#[test]
fn the_new_bundle_carries_no_quarantine() {
    let fixture = fixture();
    let zip = update_zip(&fixture, IDENTIFIER, "0.2.0");
    run(Command::new("/usr/bin/xattr")
        .args(["-w", "com.apple.quarantine", "0081;6afc0489;Safari;"])
        .arg(&zip));
    let prepared = stage(&zip, &fixture.current, "0.2.0", fixture.records.clone()).unwrap();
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
}

#[test]
fn refuses_another_version_another_app_or_a_broken_signature() {
    let fixture = fixture();
    let staging_left = |fixture: &Fixture| {
        std::fs::read_dir(&fixture.applications)
            .unwrap()
            .filter(|entry| {
                entry
                    .as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with('.')
            })
            .count()
    };
    let zip = update_zip(&fixture, IDENTIFIER, "0.2.0");
    let error = stage(&zip, &fixture.current, "0.3.0", fixture.records.clone()).unwrap_err();
    assert_eq!(error.code, cm_proto::ErrorCode::UpdateInvalid, "{error:?}");
    assert_eq!(staging_left(&fixture), 0);

    let other = update_zip(&fixture, "com.example.other", "0.2.0");
    let error = stage(&other, &fixture.current, "0.2.0", fixture.records.clone()).unwrap_err();
    assert_eq!(error.code, cm_proto::ErrorCode::UpdateInvalid, "{error:?}");

    let build = fixture.downloads.join("tampered");
    std::fs::create_dir_all(&build).unwrap();
    let app = bundle(&build, IDENTIFIER, "0.2.0");
    std::fs::write(app.join("Contents/MacOS/claude-manager"), b"#!/bin/sh\n").unwrap();
    let tampered = zipped(&app, &build);
    let error = stage(
        &tampered,
        &fixture.current,
        "0.2.0",
        fixture.records.clone(),
    )
    .unwrap_err();
    assert_eq!(error.code, cm_proto::ErrorCode::UpdateInvalid, "{error:?}");

    let garbage = fixture.downloads.join("garbage.zip");
    std::fs::write(&garbage, b"not a zip").unwrap();
    assert!(stage(&garbage, &fixture.current, "0.2.0", fixture.records.clone()).is_err());
    assert_eq!(staging_left(&fixture), 0);
}

fn opener(fixture: &Fixture) -> PathBuf {
    super::super::test_bundles::opener(
        &fixture.downloads,
        &fixture.downloads.join("opened.txt"),
        &fixture.records.join(MARKER),
    )
}

fn wait_for_log(fixture: &Fixture, line: &str) -> String {
    wait_for_line(&fixture.records.join(LOG), line)
}

#[test]
fn swaps_in_the_new_bundle_once_it_runs() {
    let fixture = fixture();
    let build = fixture.downloads.join("good");
    std::fs::create_dir_all(&build).unwrap();
    let app = bundle(&build, IDENTIFIER, "0.2.0");
    std::fs::write(app.join("Contents/Resources/LAUNCHES"), b"").unwrap();
    sign(&app);
    let zip = zipped(&app, &build);
    let prepared = stage(&zip, &fixture.current, "0.2.0", fixture.records.clone()).unwrap();
    let backup = prepared.backup.clone();
    let opener = opener(&fixture);
    prepared
        .hand_over_with(&[ended_pid()], opener.as_os_str(), 10)
        .unwrap();
    wait_for_log(&fixture, "the new app runs");
    assert_eq!(
        std::fs::read_to_string(fixture.current.join("Contents/Resources/VERSION")).unwrap(),
        "0.2.0"
    );
    assert!(
        !backup.exists(),
        "the old bundle goes once the new one runs"
    );
    let hidden: Vec<_> = std::fs::read_dir(&fixture.applications)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(hidden, ["Claude Manager.app"]);
}

#[test]
fn restores_the_old_bundle_when_the_new_one_does_not_start() {
    let fixture = fixture();
    let zip = update_zip(&fixture, IDENTIFIER, "0.2.0");
    let prepared = stage(&zip, &fixture.current, "0.2.0", fixture.records.clone()).unwrap();
    let opener = opener(&fixture);
    prepared
        .hand_over_with(&[ended_pid()], opener.as_os_str(), 1)
        .unwrap();
    wait_for_log(&fixture, "restoring the old one");
    let deadline = Instant::now() + Duration::from_secs(10);
    let opened = loop {
        let opened =
            std::fs::read_to_string(fixture.downloads.join("opened.txt")).unwrap_or_default();
        if opened.lines().count() >= 2 {
            break opened;
        }
        assert!(Instant::now() < deadline, "{opened}");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(
        opened.lines().next().unwrap().ends_with(" 0.2.0"),
        "{opened}"
    );
    assert!(
        opened.lines().nth(1).unwrap().ends_with(" 0.1.0"),
        "{opened}"
    );
    assert_eq!(
        std::fs::read_to_string(fixture.current.join("Contents/Resources/VERSION")).unwrap(),
        "0.1.0"
    );
    let names: Vec<_> = std::fs::read_dir(&fixture.applications)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(names, ["Claude Manager.app"]);
}

#[test]
fn waits_for_the_app_and_the_daemon_to_quit_before_touching_anything() {
    let fixture = fixture();
    let zip = update_zip(&fixture, IDENTIFIER, "0.2.0");
    let prepared = stage(&zip, &fixture.current, "0.2.0", fixture.records.clone()).unwrap();
    let opener = opener(&fixture);
    let mut running = Command::new("/bin/sleep").arg("1").spawn().unwrap();
    let started = Instant::now();
    prepared
        .hand_over_with(&[ended_pid(), running.id()], opener.as_os_str(), 3)
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        std::fs::read_to_string(fixture.current.join("Contents/Resources/VERSION")).unwrap(),
        "0.1.0",
        "nothing moves while the app runs"
    );
    running.wait().unwrap();
    wait_for_log(&fixture, "installed 0.2.0");
    assert!(started.elapsed() >= Duration::from_millis(900));
}

#[test]
fn changes_nothing_when_the_daemon_does_not_quit() {
    let fixture = fixture();
    let zip = update_zip(&fixture, IDENTIFIER, "0.2.0");
    let prepared = stage(&zip, &fixture.current, "0.2.0", fixture.records.clone()).unwrap();
    let opener = opener(&fixture);
    let mut stuck = Command::new("/bin/sleep").arg("30").spawn().unwrap();
    prepared
        .hand_over_with(&[ended_pid(), stuck.id()], opener.as_os_str(), 1)
        .unwrap();
    wait_for_log(&fixture, "did not quit; nothing was changed");
    stuck.kill().unwrap();
    stuck.wait().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let opened = loop {
        let opened =
            std::fs::read_to_string(fixture.downloads.join("opened.txt")).unwrap_or_default();
        if !opened.is_empty() {
            break opened;
        }
        assert!(Instant::now() < deadline, "the old app opens again");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(
        opened.trim_end().lines().collect::<Vec<_>>().len(),
        1,
        "{opened}"
    );
    assert!(
        opened.trim_end().ends_with(" 0.1.0"),
        "the old app opens again: {opened}"
    );
    assert_eq!(
        std::fs::read_to_string(fixture.current.join("Contents/Resources/VERSION")).unwrap(),
        "0.1.0"
    );
    let names: Vec<_> = std::fs::read_dir(&fixture.applications)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(names, ["Claude Manager.app"], "the staged bundle is gone");
}

#[test]
fn a_discarded_update_leaves_only_the_old_bundle() {
    let fixture = fixture();
    let zip = update_zip(&fixture, IDENTIFIER, "0.2.0");
    let prepared = stage(&zip, &fixture.current, "0.2.0", fixture.records.clone()).unwrap();
    assert!(prepared.staged.exists());
    prepared.discard();
    let names: Vec<_> = std::fs::read_dir(&fixture.applications)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(names, ["Claude Manager.app"]);
}

#[test]
fn ad_hoc_apps_pin_no_signer_and_signed_ones_pin_theirs() {
    let ad_hoc = "Executable=/A/Claude Manager.app/Contents/MacOS/claude-manager\n\
                  # designated => cdhash H\"f0a1\" or cdhash H\"9b2c\"\n";
    assert_eq!(designated_requirement(ad_hoc), Ok(None));
    let signed = "designated => identifier \"dev.zoe.claude-manager\" and certificate root = \
                  H\"5031b08ec8ef3834fc5f2fe528ca77cb95a09fe0\"\n";
    assert_eq!(
        designated_requirement(signed),
        Ok(Some(
            "=identifier \"dev.zoe.claude-manager\" and certificate root = \
             H\"5031b08ec8ef3834fc5f2fe528ca77cb95a09fe0\""
                .to_owned()
        ))
    );
    assert_eq!(designated_requirement("Executable=/A\n"), Err(()));
}

/// The ad hoc test bundles carry no requirement to enforce, so updating between them still
/// works; a real certificate's requirement is enforced by `codesign -R`.
#[test]
fn an_ad_hoc_app_names_no_requirement() {
    let fixture = fixture();
    assert_eq!(signing_requirement(&fixture.current), Ok(None));
}

#[test]
fn enforces_a_requirement_on_the_new_bundle() {
    let fixture = fixture();
    let same = format!("=identifier \"{IDENTIFIER}\"");
    assert_eq!(satisfies(&fixture.current, &same), Ok(true));
    assert_eq!(
        satisfies(&fixture.current, "=identifier \"dev.zoe.someone-else\""),
        Ok(false)
    );
    assert_eq!(
        satisfies(&fixture.current, "=anchor apple generic"),
        Ok(false)
    );
}

#[test]
fn a_leftover_copy_that_cannot_go_stops_the_update_before_anything_changes() {
    let fixture = fixture();
    let zip = update_zip(&fixture, IDENTIFIER, "0.2.0");
    let stuck = fixture
        .applications
        .join(".Claude Manager.app.previous/Contents");
    std::fs::create_dir_all(stuck.join("MacOS")).unwrap();
    std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o555)).unwrap();
    let error = stage(&zip, &fixture.current, "0.2.0", fixture.records.clone()).unwrap_err();
    std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(error.code, cm_proto::ErrorCode::UpdateFailed, "{error:?}");
    assert!(error.message.contains("in the way"), "{error:?}");
    assert_eq!(updates_left(&fixture), 0);

    let leftover = fixture.applications.join(".Claude Manager.app.previous");
    std::fs::remove_dir_all(&leftover).unwrap();
    std::os::unix::fs::symlink("/nonexistent", &leftover).unwrap();
    let prepared = stage(&zip, &fixture.current, "0.2.0", fixture.records.clone()).unwrap();
    assert!(
        std::fs::symlink_metadata(&leftover).is_err(),
        "a stale link goes"
    );
    prepared.discard();
}

#[test]
fn the_helper_changes_nothing_while_an_earlier_copy_is_in_the_way() {
    let fixture = fixture();
    let build = fixture.downloads.join("good");
    std::fs::create_dir_all(&build).unwrap();
    let app = bundle(&build, IDENTIFIER, "0.2.0");
    std::fs::write(app.join("Contents/Resources/LAUNCHES"), b"").unwrap();
    sign(&app);
    let zip = zipped(&app, &build);
    let prepared = stage(&zip, &fixture.current, "0.2.0", fixture.records.clone()).unwrap();
    // Something puts it back between staging and the swap.
    std::fs::create_dir_all(prepared.backup.join("Contents")).unwrap();
    let backup = prepared.backup.clone();
    let opener = opener(&fixture);
    prepared
        .hand_over_with(&[ended_pid()], opener.as_os_str(), 10)
        .unwrap();
    wait_for_log(&fixture, "nothing was changed");
    let opened =
        super::super::test_bundles::wait_for_lines(&fixture.downloads.join("opened.txt"), 1);
    assert!(opened.trim_end().ends_with(" 0.1.0"), "{opened}");
    assert_eq!(
        std::fs::read_to_string(fixture.current.join("Contents/Resources/VERSION")).unwrap(),
        "0.1.0"
    );
    assert!(
        backup.join("Contents").is_dir(),
        "the leftover is left alone"
    );
    assert_eq!(updates_left(&fixture), 0);
}

/// Unpacked updates still next to the app.
fn updates_left(fixture: &Fixture) -> usize {
    std::fs::read_dir(&fixture.applications)
        .unwrap()
        .filter(|entry| {
            entry
                .as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains(".update-")
        })
        .count()
}
