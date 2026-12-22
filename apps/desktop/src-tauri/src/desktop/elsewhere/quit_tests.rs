use cm_model::FolderId;
use cm_proto::{ErrorCode, Signal};

use super::*;

fn folder(path: &str, instances: Vec<InstanceId>, state: FolderState) -> FolderView {
    FolderView {
        id: FolderId::generate(),
        path: path.to_owned(),
        instances,
        read_only: Vec::new(),
        state,
        created_at: jiff::Timestamp::UNIX_EPOCH,
        workspace_of: None,
        shared_for_tasks: Vec::new(),
        issue: None,
    }
}

#[test]
fn runs_in_a_folder_the_account_can_use_its_own_first() {
    let (account, other) = (InstanceId::generate(), InstanceId::generate());
    let mut own = folder("/own", vec![account], FolderState::Ok);
    own.workspace_of = Some(account);
    let folders = [
        folder("/other", vec![other], FolderState::Ok),
        folder("/gone", vec![account], FolderState::Missing),
        folder("/shared", vec![other, account], FolderState::Ok),
        own,
    ];
    assert_eq!(usable(&folders, account).as_deref(), Some("/own"));
    assert_eq!(usable(&folders[..3], account).as_deref(), Some("/shared"));
    assert_eq!(usable(&folders[..2], account), None);
}

#[test]
fn tells_how_quitting_went_from_the_exit_status() {
    assert_eq!(outcome(ExitStatus::Code(0)).unwrap(), Quit::Ended);
    assert_eq!(outcome(ExitStatus::Code(3)).unwrap(), Quit::NoneFound);
    assert_eq!(outcome(ExitStatus::Code(4)).unwrap(), Quit::StillThere);
    assert!(outcome(ExitStatus::Code(2)).is_err());
    assert!(outcome(ExitStatus::Code(127)).is_err(), "no shell");
    assert!(outcome(ExitStatus::Signal(Signal::Kill)).is_err());
}

#[test]
fn hands_the_script_to_the_shell_with_the_app() {
    let chrome = argv(DesktopApp::Chrome);
    assert_eq!(chrome[..2], ["/bin/sh", "-c"]);
    assert_eq!(chrome[2], SCRIPT);
    assert_eq!(chrome[3..], ["quit-app", "chrome"]);
    assert_eq!(argv(DesktopApp::Claude)[4], "claude");
    let bytes: usize = chrome.iter().map(String::len).sum();
    assert!(bytes < cm_proto::MAX_ARGS_BYTES);
    assert!(!SCRIPT.contains('\0') && !SCRIPT.contains('\r'));
}

/// The script against a made-up process table (`[proc] dry`: it only prints what it would
/// signal first), as the account's Linux has it.
#[test]
fn says_a_failure_to_have_a_folder_is_one() {
    let error = ApiError::new(
        ErrorCode::TooManyFolders,
        "the shared folder limit is reached",
    )
    .with_param("limit", "64")
    .with_param("reason", "full");
    let said = no_folder(error);
    assert_eq!(said.code, ErrorCode::TooManyFolders);
    assert_eq!(said.param("step"), Some(SHARED_FOLDER));
    assert_eq!(said.param("limit"), Some("64"));
    assert_eq!(
        said.param("reason"),
        Some("full"),
        "the folder's own reason stays"
    );
}

#[cfg(unix)]
mod script {
    use std::path::Path;
    use std::process::Command;

    use super::SCRIPT;

    const DISPLAY: &str = "/usr/local/libexec/cm/cm-desktop-display";
    const CHROME: &str = "/opt/google/chrome/chrome";

    fn process(root: &Path, pid: u32, parent: u32, name: &str, exe: &str, args: &[&str]) {
        let dir = root.join(pid.to_string());
        std::fs::create_dir_all(&dir).unwrap();
        let stat = format!("{pid} ({name}) S {parent} {pid} {pid} 0 -1 4194560\n");
        std::fs::write(dir.join("stat"), stat).unwrap();
        let cmdline: String = args.iter().map(|arg| format!("{arg}\0")).collect();
        std::fs::write(dir.join("cmdline"), cmdline).unwrap();
        std::os::unix::fs::symlink(exe, dir.join("exe")).unwrap();
    }

    /// Two sessions of the account, Chrome's and Claude Desktop's, and what only looks like one.
    fn account(chrome_runs: bool) -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        let at = root.path();
        process(
            at,
            1,
            0,
            "systemd",
            "/usr/lib/systemd/systemd",
            &["/sbin/init"],
        );
        let chrome_dir = "/run/user/1000/cm-chrome.Ab12Cd";
        let dbus = "/usr/bin/dbus-run-session";
        let launcher = [
            "dbus-run-session",
            "--",
            DISPLAY,
            "session",
            "--app",
            "chrome",
            "--dir",
            chrome_dir,
        ];
        process(at, 90, 1, "dbus-run-sessio", dbus, &launcher);
        // What Chrome is to open may look like Claude Desktop's folder.
        let display = [
            DISPLAY,
            "session",
            "--app",
            "chrome",
            "--dir",
            chrome_dir,
            "--stdin-fd",
            "4",
            "https://example.com/cm-desktop.html",
        ];
        process(at, 100, 90, "cm-desktop-disp", DISPLAY, &display);
        if chrome_runs {
            process(
                at,
                101,
                100,
                "chrome",
                CHROME,
                &[CHROME, "--ozone-platform=wayland"],
            );
        }
        // A command name may hold anything, parentheses and spaces too.
        let renderer = [CHROME, "--type=renderer"];
        process(at, 102, 100, "chrome) S 1 (x", CHROME, &renderer);
        let crashpad = "/opt/google/chrome/chrome_crashpad_handler";
        process(at, 103, 100, "chrome_crashpad", crashpad, &[crashpad]);

        let claude_dir = "/run/user/1000/cm-desktop.Xy99Zz";
        let display = [DISPLAY, "session", "--dir", claude_dir, "--stdin-fd", "4"];
        process(at, 200, 1, "cm-desktop-disp", DISPLAY, &display);
        let electron = "/usr/lib/claude-desktop/electron";
        process(at, 201, 200, "claude-desktop", electron, &[electron]);
        process(
            at,
            202,
            201,
            "claude-desktop",
            electron,
            &[electron, "--type=gpu-process"],
        );

        // A shell that names the display program in its command, and a Chrome of its own.
        let mention = format!("echo {DISPLAY} session --dir {chrome_dir}");
        process(
            at,
            300,
            1,
            "bash",
            "/usr/bin/bash",
            &["bash", "-c", &mention],
        );
        process(at, 301, 300, "chrome", CHROME, &[CHROME]);
        root
    }

    /// What the script signals first, and how it exits.
    fn quit(app: &str, root: &Path) -> (Vec<String>, Option<i32>) {
        let proc = root.to_str().unwrap();
        let output = cm_platform::std_child_output(
            Command::new("/bin/sh").args(["-c", SCRIPT, "quit-app", app, proc, "dry"]),
        )
        .unwrap();
        let signals = String::from_utf8(output.stdout).unwrap();
        (
            signals.lines().map(str::to_owned).collect(),
            output.status.code(),
        )
    }

    #[test]
    fn asks_chromes_main_process_of_the_session_to_quit() {
        let root = account(true);
        assert_eq!(
            quit("chrome", root.path()),
            (vec!["INT 101".to_owned()], Some(0))
        );
    }

    #[test]
    fn asks_a_chrome_whose_files_an_update_replaced_to_quit_as_well() {
        let root = account(true);
        let exe = root.path().join("101/exe");
        std::fs::remove_file(&exe).unwrap();
        std::os::unix::fs::symlink(format!("{CHROME} (deleted)"), &exe).unwrap();
        assert_eq!(
            quit("chrome", root.path()),
            (vec!["INT 101".to_owned()], Some(0))
        );
    }

    #[test]
    fn stops_everything_claude_desktop_started() {
        let root = account(true);
        let stopped = vec!["TERM 201".to_owned(), "TERM 202".to_owned()];
        assert_eq!(quit("claude", root.path()), (stopped, Some(0)));
    }

    #[test]
    fn says_when_there_is_nothing_to_quit() {
        let empty = tempfile::tempdir().unwrap();
        assert_eq!(quit("chrome", empty.path()), (Vec::new(), Some(3)));
        // Chrome's session without Chrome: it is starting, or about to end.
        let root = account(false);
        assert_eq!(quit("chrome", root.path()), (Vec::new(), Some(4)));
        assert_eq!(quit("firefox", root.path()), (Vec::new(), Some(2)));
    }
}
