use std::os::unix::fs::PermissionsExt;
use std::process::Command;

use super::super::macos::Prepared;
use super::super::test_bundles::{
    bundle, ended_pid, names, opener, run, sign, wait_for_line, wait_for_lines,
};
use super::*;

const IDENTIFIER: &str = "dev.zoe.claude-manager.move-test";
const QUARANTINE: &str = "00c1;6afc0489;Safari;";

struct Fixture {
    dir: tempfile::TempDir,
    applications: PathBuf,
    downloads: PathBuf,
    /// Where macOS runs the downloaded app from: a read-only copy of it.
    translocated: PathBuf,
    records: PathBuf,
}

impl Fixture {
    fn location(&self) -> Location {
        Location {
            running: self.translocated.join("Claude Manager.app"),
            bundle: self.downloads.join("Claude Manager.app"),
            is_translocated: true,
        }
    }

    fn destination(&self) -> PathBuf {
        std::fs::canonicalize(&self.applications)
            .unwrap()
            .join("Claude Manager.app")
    }

    fn opened(&self) -> PathBuf {
        self.dir.path().join("opened.txt")
    }

    fn opener(&self) -> PathBuf {
        opener(
            self.dir.path(),
            &self.opened(),
            &self.records.join("launched"),
        )
    }

    fn lock(&self, folder: &Path) {
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o555)).unwrap();
    }

    fn unlock(&self, folder: &Path) {
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        for folder in [&self.applications, &self.downloads, &self.translocated] {
            let _ = std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o755));
        }
    }
}

/// A downloaded, quarantined app (`launches`: it reports that it runs once opened) and the
/// read-only copy macOS runs it from.
fn fixture(launches: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let applications = dir.path().join("Applications");
    let downloads = dir.path().join("Downloads");
    let translocated = dir.path().join("AppTranslocation/d");
    for folder in [&applications, &downloads, &translocated] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let downloaded = bundle(&downloads, IDENTIFIER, "0.2.0");
    if launches {
        std::fs::write(downloaded.join("Contents/Resources/LAUNCHES"), b"").unwrap();
        sign(&downloaded);
    }
    run(Command::new("/usr/bin/xattr")
        .args(["-r", "-w", "com.apple.quarantine", QUARANTINE])
        .arg(&downloaded));
    run(Command::new("/usr/bin/ditto")
        .arg(&downloaded)
        .arg(translocated.join("Claude Manager.app")));
    let fixture = Fixture {
        records: dir.path().join("records"),
        dir,
        applications,
        downloads,
        translocated,
    };
    fixture.lock(&fixture.translocated);
    fixture
}

fn has_quarantine(bundle: &Path) -> bool {
    let output = cm_platform::std_child_output(
        Command::new("/usr/bin/xattr")
            .args(["-r", "-p", "com.apple.quarantine"])
            .arg(bundle),
    )
    .unwrap();
    !String::from_utf8_lossy(&output.stdout).trim().is_empty()
}

fn stage_fixture(fixture: &Fixture) -> Result<Prepared, ApiError> {
    stage(
        &fixture.location(),
        &fixture.destination(),
        fixture.records.clone(),
    )
}

/// What a refused launch of the fixture's download plans, with `home` as the person's home.
fn plan_fixture(fixture: &Fixture, home: Option<&Path>) -> Plan {
    plan_refused(&fixture.location(), &fixture.applications, home)
}

#[test]
fn copies_the_running_app_next_to_its_place_without_quarantine() {
    let fixture = fixture(false);
    assert!(has_quarantine(&fixture.location().running));
    let prepared = stage_fixture(&fixture).unwrap();
    assert_eq!(prepared.current, fixture.destination());
    assert_eq!(
        prepared.staged.parent().unwrap().parent().unwrap(),
        fixture.destination().parent().unwrap()
    );
    assert!(!has_quarantine(&prepared.staged));
    assert_eq!(prepared.version, "0.2.0");
    assert_eq!(prepared.fallback, fixture.location().bundle);
    assert_eq!(prepared.retire, Some(fixture.location().bundle));
    prepared.discard();
    assert_eq!(names(&fixture.applications), Vec::<String>::new());
}

#[test]
fn moves_the_app_into_applications_and_removes_the_download_once_it_runs() {
    let fixture = fixture(true);
    let prepared = stage_fixture(&fixture).unwrap();
    prepared
        .hand_over_with(&[ended_pid()], fixture.opener().as_os_str(), 10)
        .unwrap();
    wait_for_line(&fixture.records.join("swap.log"), "the new app runs");
    assert_eq!(names(&fixture.applications), ["Claude Manager.app"]);
    assert!(!has_quarantine(&fixture.destination()));
    assert_eq!(names(&fixture.downloads), Vec::<String>::new());
    let opened = std::fs::read_to_string(fixture.opened()).unwrap();
    assert_eq!(
        opened.trim_end(),
        format!("{} 0.2.0", fixture.destination().display())
    );
}

#[test]
fn an_older_copy_in_applications_comes_back_when_the_moved_app_does_not_start() {
    let fixture = fixture(false);
    let older = bundle(&fixture.applications, IDENTIFIER, "0.1.0");
    let prepared = stage_fixture(&fixture).unwrap();
    prepared
        .hand_over_with(&[ended_pid()], fixture.opener().as_os_str(), 1)
        .unwrap();
    wait_for_line(&fixture.records.join("swap.log"), "restoring the old one");
    let opened = wait_for_lines(&fixture.opened(), 2);
    let lines: Vec<_> = opened.lines().collect();
    assert_eq!(
        lines[0],
        format!("{} 0.2.0", fixture.destination().display())
    );
    assert_eq!(
        lines[1],
        format!("{} 0.2.0", fixture.location().bundle.display()),
        "the downloaded app opens again"
    );
    assert_eq!(
        std::fs::read_to_string(older.join("Contents/Resources/VERSION")).unwrap(),
        "0.1.0"
    );
    assert_eq!(names(&fixture.applications), ["Claude Manager.app"]);
    assert_eq!(names(&fixture.downloads), ["Claude Manager.app"]);
}

#[test]
fn an_app_copied_off_a_read_only_place_leaves_it_alone() {
    let fixture = fixture(true);
    fixture.lock(&fixture.downloads);
    let prepared = stage_fixture(&fixture).unwrap();
    assert_eq!(prepared.retire, None);
    prepared
        .hand_over_with(&[ended_pid()], fixture.opener().as_os_str(), 10)
        .unwrap();
    wait_for_line(&fixture.records.join("swap.log"), "the new app runs");
    fixture.unlock(&fixture.downloads);
    assert_eq!(names(&fixture.downloads), ["Claude Manager.app"]);
    assert_eq!(names(&fixture.applications), ["Claude Manager.app"]);
}

#[test]
fn never_replaces_another_app_of_that_name() {
    let fixture = fixture(false);
    bundle(&fixture.applications, "com.example.other", "9.0.0");
    let error = stage_fixture(&fixture).unwrap_err();
    assert_eq!(error.code, ErrorCode::AppMoveFailed, "{error:?}");
    assert_eq!(error.param("path"), fixture.location().bundle.to_str());
    assert_eq!(names(&fixture.applications), ["Claude Manager.app"]);
}

#[test]
fn has_nowhere_to_go_from_applications_or_into_a_locked_folder() {
    let fixture = fixture(false);
    let installed = Location {
        bundle: fixture.applications.join("Claude Manager.app"),
        is_translocated: false,
        ..fixture.location()
    };
    assert_eq!(
        plan_move(&installed, &fixture.applications),
        Plan::Manual(NOWHERE)
    );

    fixture.lock(&fixture.applications);
    assert_eq!(plan_fixture(&fixture, None), Plan::Manual(NOWHERE));
    let error = carry_out(
        &fixture.location(),
        plan_fixture(&fixture, None),
        fixture.records.clone(),
    )
    .err()
    .unwrap();
    assert_eq!(error.code, ErrorCode::AppMoveFailed, "{error:?}");
    fixture.unlock(&fixture.applications);
    assert_eq!(names(&fixture.applications), Vec::<String>::new());
}

#[test]
fn moves_into_the_persons_own_applications_folder_when_the_main_one_is_locked() {
    let fixture = fixture(true);
    let home = fixture.dir.path().join("home");
    std::fs::create_dir(&home).unwrap();
    fixture.lock(&fixture.applications);
    let own = std::fs::canonicalize(&home)
        .unwrap()
        .join("Applications/Claude Manager.app");
    assert_eq!(plan_fixture(&fixture, Some(&home)), Plan::Move(own.clone()));

    let Settle::Move(prepared) = carry_out(
        &fixture.location(),
        plan_fixture(&fixture, Some(&home)),
        fixture.records.clone(),
    )
    .unwrap() else {
        panic!("expected a move");
    };
    assert_eq!(prepared.current, own);
    prepared
        .hand_over_with(&[ended_pid()], fixture.opener().as_os_str(), 10)
        .unwrap();
    wait_for_line(&fixture.records.join("swap.log"), "the new app runs");
    fixture.unlock(&fixture.applications);
    assert_eq!(names(&home.join("Applications")), ["Claude Manager.app"]);
    assert_eq!(names(&fixture.applications), Vec::<String>::new());
}

#[test]
fn opens_a_translocated_copy_where_it_already_is() {
    let fixture = fixture(false);
    let home = fixture.dir.path().join("home");
    let own = home.join("Applications/Tools");
    std::fs::create_dir_all(&own).unwrap();
    let installed = bundle(&own, IDENTIFIER, "0.2.0");
    run(Command::new("/usr/bin/xattr")
        .args(["-r", "-w", "com.apple.quarantine", QUARANTINE])
        .arg(&installed));
    let location = Location {
        bundle: installed.clone(),
        ..fixture.location()
    };
    // Even with the main Applications folder writable, it stays where the person put it.
    let plan = plan_refused(&location, &fixture.applications, Some(&home));
    assert_eq!(plan, Plan::Reopen(installed.clone()));
    let Settle::Open(opened) = carry_out(&location, plan, fixture.records.clone()).unwrap() else {
        panic!("expected to open it in place");
    };
    assert_eq!(opened, installed);
    assert!(!has_quarantine(&installed));
    assert_eq!(names(&fixture.applications), Vec::<String>::new());
}

#[test]
fn opens_the_same_or_a_newer_copy_instead_of_replacing_it() {
    for version in ["0.2.0", "0.10.0"] {
        let fixture = fixture(false);
        let installed = bundle(&fixture.applications, IDENTIFIER, version);
        run(Command::new("/usr/bin/xattr")
            .args(["-r", "-w", "com.apple.quarantine", QUARANTINE])
            .arg(&installed));
        let plan = plan_fixture(&fixture, None);
        assert_eq!(plan, Plan::Open(fixture.destination()), "{version}");
        assert_eq!(plan.kind(), SettleKind::Open);
        let Settle::Open(opened) =
            carry_out(&fixture.location(), plan, fixture.records.clone()).unwrap()
        else {
            panic!("expected to open the installed copy");
        };
        assert_eq!(opened, fixture.destination());
        assert!(!has_quarantine(&installed));
        assert_eq!(
            std::fs::read_to_string(installed.join("Contents/Resources/VERSION")).unwrap(),
            version
        );
        assert_eq!(names(&fixture.applications), ["Claude Manager.app"]);
        assert_eq!(names(&fixture.downloads), ["Claude Manager.app"]);
    }
}

#[test]
fn replaces_only_an_older_copy_of_the_same_app() {
    let fixture = fixture(false);
    bundle(&fixture.applications, IDENTIFIER, "0.1.9");
    assert_eq!(
        plan_fixture(&fixture, None),
        Plan::Move(fixture.destination())
    );
    let fixture = fixture_with_other_app();
    assert_eq!(plan_fixture(&fixture, None), Plan::Manual(OTHER_APP));
}

fn fixture_with_other_app() -> Fixture {
    let fixture = fixture(false);
    bundle(&fixture.applications, "com.example.other", "9.0.0");
    fixture
}

#[test]
fn compares_dotted_versions_by_number() {
    assert_eq!(is_older("0.1.9", "0.1.33"), Some(true));
    assert_eq!(is_older("0.1.33", "0.1.33"), Some(false));
    assert_eq!(is_older("0.2.0", "0.1.33"), Some(false));
    assert_eq!(is_older("0.1", "0.1.0"), Some(true));
    assert_eq!(is_older("0.1.33-beta", "0.1.33"), None);
}

#[test]
fn a_leftover_copy_that_cannot_go_stops_the_move_before_anything_changes() {
    let fixture = fixture(false);
    let backup = fixture
        .destination()
        .parent()
        .unwrap()
        .join(".Claude Manager.app.previous");
    let stuck = backup.join("Contents");
    std::fs::create_dir_all(stuck.join("MacOS")).unwrap();
    fixture.lock(&stuck);
    let error = stage_fixture(&fixture).unwrap_err();
    fixture.unlock(&stuck);
    assert_eq!(error.code, ErrorCode::AppMoveFailed, "{error:?}");
    assert!(error.message.contains("in the way"), "{error:?}");
    assert_eq!(
        names(&fixture.applications),
        [".Claude Manager.app.previous"]
    );
}
