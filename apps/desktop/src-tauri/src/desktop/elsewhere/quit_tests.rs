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

/// The script against a made-up process table, as the account's Linux has it (`[proc] dry`: it
/// only prints what it would signal first; `[proc] rehearse`: all of it).
#[cfg(unix)]
mod script {
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::process::Command;

    use super::SCRIPT;

    const DISPLAY: &str = "/usr/local/libexec/cm/cm-desktop-display";
    const CHROME: &str = "/opt/google/chrome/chrome";
    const CLAUDE: &str = "/usr/lib/claude-desktop/claude-desktop";
    /// Goes before the script, for its `sleep`: each says how long it is, and ends the processes
    /// whose time has come (`$ends`: after how many of them, and which). Claude Desktop's display
    /// program, 200, adopts their children, as Linux has it do.
    const CLOCK: &str = r#"
slept=0
sleep() {
    slept=$((slept + 1))
    echo "$1"
    for end in $ends; do
        [ "${end%%:*}" = "$slept" ] || continue
        rm -r "$proc/${end#*:}"
        for child in "$proc"/*/stat; do
            read -r line <"$child"
            case $line in *") S ${end#*:} "*) echo "${line%%")"*}) S 200 " >"$child" ;; esac
        done
    done
}
"#;
    /// How long each sleep of the script is, in milliseconds.
    const SLEEP: u64 = 250;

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
        // Its processes write their arguments as one, a moment after they start.
        let main = format!("{CLAUDE} --ozone-platform=wayland");
        process(at, 201, 200, "claude-desktop", CLAUDE, &[&main]);
        let network = format!("{CLAUDE} --type=utility --lang=en-US");
        process(at, 202, 201, "claude-desktop", CLAUDE, &[&network]);
        let keyring = "/usr/bin/gnome-keyring-daemon";
        process(at, 203, 200, "gnome-keyring-d", keyring, &[keyring]);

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

    /// `pid` runs `exe` from now on.
    fn runs(root: &Path, pid: u32, exe: &str) {
        let link = root.join(format!("{pid}/exe"));
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(exe, &link).unwrap();
    }

    /// What `script` says about the processes of `root`, and how it exits.
    fn run(
        script: &str,
        app: &str,
        root: &Path,
        how: &str,
        env: &[(&str, &str)],
    ) -> (Vec<String>, Option<i32>) {
        let proc = root.to_str().unwrap();
        let output = cm_platform::std_child_output(
            Command::new("/bin/sh")
                .args(["-c", script, "quit-app", app, proc, how])
                .envs(env.iter().copied()),
        )
        .unwrap();
        let said = String::from_utf8(output.stdout).unwrap();
        (
            said.lines().map(str::to_owned).collect(),
            output.status.code(),
        )
    }

    /// What the script signals first, and how it exits.
    fn quit(app: &str, root: &Path) -> (Vec<String>, Option<i32>) {
        run(SCRIPT, app, root, "dry", &[])
    }

    /// Everything the script signals, after how many milliseconds, and how it exits, when the
    /// processes of `ends` end after theirs. No time passes for real.
    fn rehearse(app: &str, root: &Path, ends: &[(u64, u32)]) -> (Vec<String>, Option<i32>) {
        let ends: Vec<String> = ends
            .iter()
            .map(|(at, pid)| format!("{}:{pid}", at / SLEEP))
            .collect();
        let script = format!("{CLOCK}{SCRIPT}");
        let ends = ends.join(" ");
        let env = [("ends", ends.as_str())];
        let (said, exit) = run(&script, app, root, "rehearse", &env);
        let mut now = 0;
        let mut signals = Vec::new();
        for line in said {
            if line == "0.25" {
                now += SLEEP;
            } else {
                signals.push(format!("{now} {line}"));
            }
        }
        (signals, exit)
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
        runs(root.path(), 101, &format!("{CHROME} (deleted)"));
        assert_eq!(
            quit("chrome", root.path()),
            (vec!["INT 101".to_owned()], Some(0))
        );
    }

    #[test]
    fn a_chrome_that_quits_as_asked_is_not_stopped_and_one_that_does_not_is() {
        let root = account(true);
        let (signals, exit) = rehearse("chrome", root.path(), &[(1500, 101), (2500, 100)]);
        assert_eq!(signals, ["0 INT 101"]);
        assert_eq!(exit, Some(0));

        let root = account(true);
        let (signals, exit) = rehearse("chrome", root.path(), &[]);
        assert_eq!(
            signals,
            [
                "0 INT 101",
                "8000 TERM 101",
                "13000 KILL 101",
                "13000 KILL 102",
                "13000 KILL 103",
            ]
        );
        assert_eq!(exit, Some(4));
    }

    #[test]
    fn asks_claude_desktops_main_process_alone_first() {
        let main = (vec!["TERM 201".to_owned()], Some(0));
        let root = account(true);
        assert_eq!(quit("claude", root.path()), main);
        // An update replaced its files while it was open.
        runs(root.path(), 201, &format!("{CLAUDE} (deleted)"));
        assert_eq!(quit("claude", root.path()), main);
    }

    #[test]
    fn asks_a_claude_desktop_its_package_put_elsewhere_the_same() {
        let elsewhere = tempfile::tempdir().unwrap();
        let program = elsewhere.path().join("claude desktop");
        std::fs::write(&program, "").unwrap();
        std::fs::set_permissions(&program, Permissions::from_mode(0o755)).unwrap();
        let command = elsewhere.path().join("claude-desktop");
        std::os::unix::fs::symlink(&program, command).unwrap();
        let root = account(true);
        let program = std::fs::canonicalize(program).unwrap();
        runs(root.path(), 201, program.to_str().unwrap());

        let path = std::env::var("PATH").unwrap();
        let path = format!("{}:{path}", elsewhere.path().display());
        let env = [("PATH", path.as_str())];
        let asked = run(SCRIPT, "claude", root.path(), "dry", &env);
        assert_eq!(asked, (vec!["TERM 201".to_owned()], Some(0)));
    }

    #[test]
    fn stops_the_rest_of_claude_desktop_once_its_main_process_has_quit() {
        let root = account(true);
        let ends = [(1500, 201), (2000, 202), (2000, 203), (2500, 200)];
        let (signals, exit) = rehearse("claude", root.path(), &ends);
        assert_eq!(signals, ["0 TERM 201", "1500 TERM 202", "1500 TERM 203"]);
        assert_eq!(exit, Some(0));
    }

    #[test]
    fn a_claude_desktop_that_does_not_quit_is_killed_within_five_seconds() {
        let root = account(true);
        let (signals, exit) = rehearse("claude", root.path(), &[]);
        assert_eq!(
            signals,
            [
                "0 TERM 201",
                "4000 TERM 201",
                "4000 TERM 202",
                "4000 TERM 203",
                "5000 KILL 201",
                "5000 KILL 202",
                "5000 KILL 203",
            ]
        );
        assert_eq!(exit, Some(4));
    }

    #[test]
    fn what_claude_desktop_started_has_a_second_at_least_to_stop() {
        for quits in [250, 1000, 2500, 4000] {
            let root = account(true);
            let (signals, _) = rehearse("claude", root.path(), &[(quits, 201), (quits, 203)]);
            assert_eq!(
                signals[..2],
                ["0 TERM 201".to_owned(), format!("{quits} TERM 202")]
            );
            let killed = signals[2].strip_suffix(" KILL 202").unwrap();
            let killed: u64 = killed.parse().unwrap();
            assert!(
                (quits + 1000..=5000).contains(&killed),
                "{quits}: {signals:?}"
            );
        }
    }

    #[test]
    fn stops_a_claude_desktop_all_at_once_when_nobody_can_tell_its_main_process() {
        let root = account(true);
        runs(root.path(), 201, "/opt/claude/electron");
        let all = ["TERM 201", "TERM 202", "TERM 203"].map(str::to_owned);
        assert_eq!(quit("claude", root.path()), (all.to_vec(), Some(0)));
        let (signals, exit) = rehearse("claude", root.path(), &[]);
        assert_eq!(
            signals,
            [
                "0 TERM 201",
                "0 TERM 202",
                "0 TERM 203",
                "5000 KILL 201",
                "5000 KILL 202",
                "5000 KILL 203",
            ]
        );
        assert_eq!(exit, Some(4));
    }

    #[test]
    fn says_when_there_is_nothing_to_quit() {
        let empty = tempfile::tempdir().unwrap();
        assert_eq!(quit("chrome", empty.path()), (Vec::new(), Some(3)));
        assert_eq!(quit("claude", empty.path()), (Vec::new(), Some(3)));
        // Chrome's session without Chrome: it is starting, or about to end.
        let root = account(false);
        assert_eq!(quit("chrome", root.path()), (Vec::new(), Some(4)));
        // Claude Desktop's with nothing in it yet.
        for pid in ["201", "202", "203"] {
            std::fs::remove_dir_all(root.path().join(pid)).unwrap();
        }
        assert_eq!(quit("claude", root.path()), (Vec::new(), Some(4)));
        assert_eq!(quit("firefox", root.path()), (Vec::new(), Some(2)));
    }
}
