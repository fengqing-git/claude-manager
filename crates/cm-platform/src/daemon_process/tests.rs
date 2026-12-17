use super::*;

fn facts(is_same_user: Option<bool>, location: Location) -> Facts {
    Facts {
        is_same_user,
        location,
    }
}

const APP: &str = "dev.zoe.claude-manager.dev";

#[cfg(not(windows))]
const DAEMON: &str = "/Applications/Claude Manager.app/Contents/MacOS/cm-daemon";
#[cfg(windows)]
const DAEMON: &str = r"C:\Program Files\Claude Manager\CM-Daemon.EXE";

#[test]
fn refuses_other_users_and_unreadable_ones_first() {
    let bundle = || Location::Bundle(Some(APP.to_owned()));
    let daemon = Path::new(DAEMON);
    assert_eq!(
        judge(
            PROGRAM_NAME,
            daemon,
            &facts(Some(false), bundle()),
            APP,
            true
        ),
        Err(Refusal::OtherUser)
    );
    assert_eq!(
        judge(PROGRAM_NAME, daemon, &facts(None, bundle()), APP, true),
        Err(Refusal::Unreadable)
    );
}

#[test]
fn only_the_cm_daemon_program_counts() {
    for other in [
        "/bin/sleep",
        "/Applications/Claude Manager.app/Contents/MacOS/cm",
    ] {
        assert_eq!(
            judge(
                PROGRAM_NAME,
                Path::new(other),
                &facts(Some(true), Location::Elsewhere),
                APP,
                true
            ),
            Err(Refusal::OtherProgram),
            "{other}"
        );
    }
}

#[test]
fn the_apps_main_program_is_told_the_same_way() {
    let app = Path::new(DAEMON).with_file_name(APP_PROGRAM);
    let elsewhere = facts(Some(true), Location::Elsewhere);
    assert_eq!(judge(APP_PROGRAM, &app, &elsewhere, APP, true), Ok(()));
    assert_eq!(
        judge(APP_PROGRAM, Path::new(DAEMON), &elsewhere, APP, true),
        Err(Refusal::OtherProgram)
    );
    // This test program is neither.
    assert!(!is_app_process(std::process::id(), Profile::Dev).unwrap());
}

#[test]
fn a_bundle_must_be_this_apps() {
    let daemon = Path::new(DAEMON);
    let judged = |location| {
        judge(
            PROGRAM_NAME,
            daemon,
            &facts(Some(true), location),
            APP,
            false,
        )
    };
    #[cfg(not(windows))]
    {
        assert_eq!(judged(Location::Bundle(Some(APP.to_owned()))), Ok(()));
        assert_eq!(
            judged(Location::Bundle(Some("dev.zoe.claude-manager".to_owned()))),
            Err(Refusal::OtherApp)
        );
        assert_eq!(judged(Location::Bundle(None)), Err(Refusal::Unreadable));
    }
    #[cfg(windows)]
    assert_eq!(judged(Location::InstallFolder), Ok(()));
}

#[test]
fn a_build_folder_counts_only_outside_the_installed_app() {
    let daemon = Path::new(DAEMON);
    let elsewhere = facts(Some(true), Location::Elsewhere);
    assert_eq!(judge(PROGRAM_NAME, daemon, &elsewhere, APP, true), Ok(()));
    assert_eq!(
        judge(PROGRAM_NAME, daemon, &elsewhere, APP, false),
        Err(Refusal::OtherLocation)
    );
}

#[test]
fn believes_the_pid_file_only_while_the_lock_is_held() {
    let dir = tempfile::TempDir::new().unwrap();
    let paths = Paths::with_root(Profile::Dev, dir.path().join("data"));
    std::fs::create_dir_all(paths.run_dir()).unwrap();
    assert_eq!(recorded_daemon_pid(&paths).unwrap(), None);

    std::fs::write(paths.pid_file(), "4242\n").unwrap();
    assert_eq!(recorded_daemon_pid(&paths).unwrap(), None);
    let lock = crate::SingleInstanceLock::try_acquire(&paths.lock_file())
        .unwrap()
        .unwrap();
    assert_eq!(recorded_daemon_pid(&paths).unwrap(), Some(4242));

    for garbage in ["", "0", "-1", "pid", "4242 4243", &"9".repeat(40)] {
        std::fs::write(paths.pid_file(), garbage).unwrap();
        assert_eq!(recorded_daemon_pid(&paths).unwrap(), None, "{garbage:?}");
    }
    drop(lock);
    std::fs::write(paths.pid_file(), "4242\n").unwrap();
    // The lock is free again; a moment may pass before another test's child lets go of it.
    let deadline = Instant::now() + Duration::from_secs(2);
    while recorded_daemon_pid(&paths).unwrap().is_some() {
        assert!(Instant::now() < deadline, "the lock was released");
        std::thread::sleep(POLL_INTERVAL);
    }
}

#[cfg(unix)]
#[test]
fn never_follows_a_linked_pid_file() {
    let dir = tempfile::TempDir::new().unwrap();
    let paths = Paths::with_root(Profile::Dev, dir.path().join("data"));
    std::fs::create_dir_all(paths.run_dir()).unwrap();
    let elsewhere = dir.path().join("elsewhere");
    std::fs::write(&elsewhere, "4242\n").unwrap();
    std::os::unix::fs::symlink(&elsewhere, paths.pid_file()).unwrap();
    let _lock = crate::SingleInstanceLock::try_acquire(&paths.lock_file())
        .unwrap()
        .unwrap();
    assert!(!matches!(recorded_daemon_pid(&paths), Ok(Some(_))));
}

#[cfg(target_os = "macos")]
mod live {
    //! Real processes: copies of this test program named `cm-daemon`, which run
    //! [`stand_in_daemon`] and wait. Every one is killed and reaped when its guard drops.

    use std::process::{Child, Command, Stdio};

    use super::*;
    use crate::spawn_std_child;

    const STAND_IN: &str = "STAND_IN_DAEMON";
    const STAND_IN_TEST: &str = "daemon_process::tests::live::stand_in_daemon";
    const GRACE: Duration = Duration::from_secs(10);

    #[test]
    #[ignore = "started by the other tests as a stand-in background service"]
    fn stand_in_daemon() {
        if std::env::var_os(STAND_IN).is_some() {
            std::thread::sleep(Duration::from_secs(60));
        }
    }

    struct Reaped(Child);

    impl Drop for Reaped {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    impl Reaped {
        fn pid(&self) -> u32 {
            self.0.id()
        }
    }

    /// A copy of this test program at `path`.
    fn stand_in_at(path: &Path) -> PathBuf {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::copy(std::env::current_exe().unwrap(), path).unwrap();
        path.to_owned()
    }

    /// `<root>/<name>.app` holding a stand-in daemon, with `identifier` in its Info.plist.
    fn bundle_with(root: &Path, name: &str, identifier: &str) -> PathBuf {
        let bundle = root.join(format!("{name}.app"));
        let program = stand_in_at(&bundle.join("Contents/MacOS/cm-daemon"));
        std::fs::write(
            bundle.join("Contents/Info.plist"),
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict>\
                 <key>CFBundleIdentifier</key><string>{identifier}</string>\
                 <key>CFBundleExecutable</key><string>cm-daemon</string>\
                 </dict></plist>\n"
            ),
        )
        .unwrap();
        program
    }

    /// Starts `program`; with `ignores_term` through a shell that leaves SIGTERM ignored.
    fn start(program: &Path, ignores_term: bool) -> Reaped {
        let mut command = if ignores_term {
            let mut shell = Command::new("/bin/sh");
            shell
                .arg("-c")
                .arg("trap '' TERM; exec \"$0\" \"$@\"")
                .arg(program);
            shell
        } else {
            Command::new(program)
        };
        command
            .args([
                STAND_IN_TEST,
                "--exact",
                "--ignored",
                "--test-threads=1",
                "-q",
            ])
            .env(STAND_IN, "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let child = Reaped(spawn_std_child(&mut command).unwrap());
        let real = std::fs::canonicalize(program).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !matches!(ProcessIdentity::of(child.pid()), Ok(Some(now)) if now.executable == real) {
            assert!(Instant::now() < deadline, "the stand-in started");
            std::thread::sleep(POLL_INTERVAL);
        }
        child
    }

    fn inspect(child: &Reaped, profile: Profile) -> DaemonProcess {
        DaemonProcess::inspect(child.pid(), profile)
            .unwrap()
            .unwrap()
    }

    #[test]
    fn refuses_a_program_that_is_not_cm_daemon() {
        let mut command = Command::new("/bin/sleep");
        command.arg("60");
        let sleeper = Reaped(spawn_std_child(&mut command).unwrap());
        let process = inspect(&sleeper, Profile::Dev);
        assert_eq!(process.refusal(), Some(Refusal::OtherProgram));
        assert!(matches!(
            process.stop(Duration::ZERO),
            Err(StopError::NotVerified(Refusal::OtherProgram))
        ));
        assert!(process.is_running());
    }

    #[test]
    fn refuses_a_process_of_another_user() {
        // launchd belongs to root; macOS doesn't even let this user look at it.
        match DaemonProcess::inspect(1, Profile::Dev) {
            Ok(Some(process)) => assert_eq!(process.refusal(), Some(Refusal::OtherUser)),
            Ok(None) => panic!("launchd runs"),
            Err(error) => assert_eq!(error.kind(), io::ErrorKind::PermissionDenied),
        }
    }

    #[test]
    fn a_process_that_exited_is_no_daemon() {
        let dir = tempfile::TempDir::new().unwrap();
        let mut child = start(&stand_in_at(&dir.path().join("cm-daemon")), false);
        let pid = child.pid();
        child.0.kill().unwrap();
        child.0.wait().unwrap();
        assert!(DaemonProcess::inspect(pid, Profile::Dev).unwrap().is_none());
        assert!(
            DaemonProcess::inspect(999_999_999, Profile::Dev)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn accepts_this_apps_bundle_wherever_it_is() {
        let dir = tempfile::TempDir::new().unwrap();
        let program = bundle_with(dir.path(), "Claude Manager", APP);
        let child = start(&program, false);
        let process = inspect(&child, Profile::Dev);
        assert!(process.is_verified(), "{:?}", process.refusal());
        assert_eq!(
            inspect(&child, Profile::Prod).refusal(),
            Some(Refusal::OtherApp)
        );
    }

    #[test]
    fn refuses_another_apps_bundle() {
        let dir = tempfile::TempDir::new().unwrap();
        let program = bundle_with(dir.path(), "Other", "com.example.other");
        let child = start(&program, false);
        let process = inspect(&child, Profile::Dev);
        assert_eq!(process.refusal(), Some(Refusal::OtherApp));
        assert!(process.stop(Duration::ZERO).is_err());
        assert!(process.is_running());
    }

    #[test]
    fn accepts_a_build_folder_outside_the_installed_app() {
        let dir = tempfile::TempDir::new().unwrap();
        let program = stand_in_at(&dir.path().join("target/debug/cm-daemon"));
        let child = start(&program, false);
        let process = inspect(&child, Profile::Dev);
        assert!(process.is_verified(), "{:?}", process.refusal());
        assert_eq!(process.runs_program(&program), Some(true));
        let elsewhere = stand_in_at(&dir.path().join("other/cm-daemon"));
        assert_eq!(process.runs_program(&elsewhere), Some(false));
        assert_eq!(process.runs_program(&dir.path().join("missing")), None);
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&program, &link).unwrap();
        assert_eq!(process.runs_program(&link), Some(true));
    }

    #[test]
    fn asks_a_daemon_to_stop_first() {
        let dir = tempfile::TempDir::new().unwrap();
        let mut child = start(&stand_in_at(&dir.path().join("cm-daemon")), false);
        let process = inspect(&child, Profile::Dev);
        assert_eq!(process.stop(GRACE).unwrap(), Stopped::Terminated);
        let status = child.0.wait().unwrap();
        assert_eq!(
            std::os::unix::process::ExitStatusExt::signal(&status),
            Some(libc::SIGTERM)
        );
        assert_eq!(process.stop(GRACE).unwrap(), Stopped::AlreadyGone);
    }

    #[test]
    fn kills_a_daemon_that_ignores_the_request() {
        let dir = tempfile::TempDir::new().unwrap();
        let mut child = start(&stand_in_at(&dir.path().join("cm-daemon")), true);
        let process = inspect(&child, Profile::Dev);
        assert!(process.is_verified(), "{:?}", process.refusal());
        assert_eq!(
            process.stop(Duration::from_millis(300)).unwrap(),
            Stopped::Killed
        );
        let status = child.0.wait().unwrap();
        assert_eq!(
            std::os::unix::process::ExitStatusExt::signal(&status),
            Some(libc::SIGKILL)
        );
    }
}
