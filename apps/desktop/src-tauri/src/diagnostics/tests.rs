use cm_model::Profile;
use cm_proto::ErrorCode;

use super::*;

struct Fixture {
    _dir: tempfile::TempDir,
    home: PathBuf,
    paths: Paths,
}

fn fixture() -> Fixture {
    let dir = tempfile::TempDir::new().unwrap();
    let home = dir.path().join("Users").join("someone");
    let paths = Paths::with_root(Profile::Dev, home.join("cm"));
    std::fs::create_dir_all(paths.log_dir()).unwrap();
    Fixture {
        _dir: dir,
        home,
        paths,
    }
}

fn facts(fixture: &Fixture, daemon: Result<Option<DaemonProcess>, ApiError>) -> Facts {
    Facts {
        app_version: "0.1.31".to_owned(),
        app_id: "dev.zoe.claude-manager.dev".to_owned(),
        system: "macOS 27.2 (27C5)".to_owned(),
        arch: "aarch64",
        home: Some(fixture.home.clone()),
        paths: fixture.paths.clone(),
        gui_log_dir: Some(fixture.paths.log_dir().to_owned()),
        connection: ConnectionState::Connecting,
        daemon,
        daemon_program: None,
    }
}

#[test]
fn reports_the_basics_with_the_home_folder_as_a_tilde() {
    let fixture = fixture();
    let text = render(&facts(&fixture, Ok(None)));
    assert!(
        text.contains("App: 0.1.31 (dev.zoe.claude-manager.dev)"),
        "{text}"
    );
    assert!(text.contains("System: macOS 27.2 (27C5) aarch64"), "{text}");
    assert!(text.contains("Data folder: ~/cm\n"), "{text}");
    assert!(text.contains("Logs folder: ~/cm/logs\n"), "{text}");
    assert!(text.contains("Connection: connecting"), "{text}");
    assert!(
        text.contains("Background service: nothing holds the data folder"),
        "{text}"
    );
    assert!(!text.contains(&*fixture.home.to_string_lossy()), "{text}");
}

#[test]
fn says_when_the_daemon_could_not_be_looked_up() {
    let fixture = fixture();
    let error = ApiError::new(ErrorCode::Internal, "no");
    let text = render(&facts(&fixture, Err(error)));
    assert!(
        text.contains("Background service: could not be looked up (internal)"),
        "{text}"
    );
}

#[test]
fn describes_a_process_that_is_not_the_daemon() {
    let fixture = fixture();
    let me = DaemonProcess::inspect(std::process::id(), Profile::Dev)
        .unwrap()
        .unwrap();
    let mut facts = facts(&fixture, Ok(Some(me)));
    facts.daemon_program = Some(std::env::current_exe().unwrap());
    let text = render(&facts);
    assert!(
        text.contains(&format!("Background service: pid {}, ", std::process::id())),
        "{text}"
    );
    assert!(
        text.contains("Verified as this app's: no, its program is not cm-daemon"),
        "{text}"
    );
    assert!(text.contains("Runs this app's own program: yes"), "{text}");
}

#[test]
fn ends_with_the_last_lines_of_both_logs_masked() {
    let fixture = fixture();
    let logs = fixture.paths.log_dir();
    let home = fixture.home.display();
    let gui: String = (1..=250)
        .map(|n| format!("line {n} {home}/Developer/app mail someone@example.com\n"))
        .collect();
    std::fs::write(logs.join("gui.log"), gui).unwrap();
    std::fs::write(logs.join("daemon.2026-11-16.log"), "older day\n").unwrap();
    std::fs::write(
        logs.join("daemon.2026-11-17.log"),
        "token=abcdefghijklmnop123456 newest day\n",
    )
    .unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        logs.join("daemon.2026-11-16.log"),
        logs.join("daemon.2026-11-18.log"),
    )
    .unwrap();

    let text = render(&facts(&fixture, Ok(None)));
    assert!(text.contains("=== gui.log (last 200 lines) ==="), "{text}");
    assert!(!text.contains("line 50 "), "{text}");
    assert!(text.contains("line 51 ~/Developer/app"), "{text}");
    assert!(text.contains("line 250 "), "{text}");
    assert!(!text.contains("someone@example.com"), "{text}");
    assert!(
        text.contains("=== daemon.2026-11-17.log (last 200 lines) ==="),
        "{text}"
    );
    assert!(text.contains("newest day"), "{text}");
    assert!(!text.contains("abcdefghijklmnop123456"), "{text}");
    assert!(!text.contains("older day"), "{text}");
}

#[test]
fn says_when_a_log_is_missing() {
    let fixture = fixture();
    let text = render(&facts(&fixture, Ok(None)));
    assert!(text.contains("=== gui.log (last 200 lines) ==="), "{text}");
    assert!(text.contains("(could not read it: "), "{text}");
}

#[test]
fn keeps_whole_lines_from_the_end() {
    assert_eq!(keep_end("short\n", 100), "short\n");
    assert_eq!(keep_end("one\ntwo\nthree\n", 8), "three\n");
    assert_eq!(keep_end("éé\nab\n", 4), "ab\n");
}
