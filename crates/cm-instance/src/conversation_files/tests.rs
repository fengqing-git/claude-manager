use std::fs;
use std::path::Path;
use std::process::Command;

use super::*;

const SESSION: &str = "6f1d2c3b-4a5e-4f60-8172-93a4b5c6d7e8";
const OTHER: &str = "7a2e3d4c-5b6f-4071-9283-a4b5c6d7e8f9";

fn touch(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, b"{}\n").unwrap();
}

/// Runs the helper as Linux would, with `home` as the user's home folder.
fn helper(home: &Path, arguments: &[&str]) -> serde_json::Value {
    let output = cm_platform::std_child_output(
        Command::new("python3")
            .arg("-I")
            .arg("-c")
            .arg(SCRIPT)
            .args(arguments)
            .env("HOME", home),
    )
    .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn removes_only_what_is_named_after_the_session() {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path();
    let claude = home.join(".claude");
    let project = claude.join("projects/-home-george-app");
    let elsewhere = claude.join("projects/-home-george-site");
    let mine = [
        project.join(format!("{SESSION}.jsonl")),
        project.join(format!("{SESSION}/subagents/agent-1.jsonl")),
        project.join(format!("{SESSION}/tool-results/out.txt")),
        elsewhere.join(format!("{SESSION}.jsonl")),
        claude.join(format!("file-history/{SESSION}/abc@v1")),
        claude.join(format!("session-env/{SESSION}/hook-1.sh")),
        claude.join(format!("tasks/{SESSION}/1.json")),
        claude.join(format!("todos/{SESSION}-agent-{SESSION}.json")),
        claude.join(format!("debug/{SESSION}.txt")),
    ];
    let kept = [
        project.join(format!("{OTHER}.jsonl")),
        project.join(format!("{OTHER}/subagents/agent-1.jsonl")),
        project.join("memory/MEMORY.md"),
        claude.join(format!("file-history/{OTHER}/abc@v1")),
        claude.join(format!("todos/{OTHER}-agent-{OTHER}.json")),
        claude.join(format!("todos/{SESSION}.json.bak")),
        claude.join("history.jsonl"),
        claude.join("sessions/123.json"),
    ];
    for path in mine.iter().chain(&kept) {
        touch(path);
    }
    // A link named after the session goes; what it points to stays.
    let target = home.join("outside");
    fs::create_dir(&target).unwrap();
    touch(&target.join("precious.txt"));
    std::os::unix::fs::symlink(&target, claude.join(format!("session-env/{OTHER}"))).unwrap();
    fs::remove_dir_all(claude.join(format!("session-env/{SESSION}"))).unwrap();
    std::os::unix::fs::symlink(&target, claude.join(format!("session-env/{SESSION}"))).unwrap();

    let answer = helper(home, &["remove", SESSION]);
    assert_eq!(answer["failed"], 0, "{answer}");
    assert_eq!(answer["kept"], 0, "{answer}");
    assert_eq!(answer["removed"], 8, "{answer}");
    for path in &mine {
        assert!(!path.exists(), "{} was left", path.display());
    }
    assert!(!project.join(SESSION).exists());
    for path in &kept {
        assert!(path.exists(), "{} was removed", path.display());
    }
    assert!(target.join("precious.txt").exists());
    assert!(project.is_dir(), "the project folder stays");
    assert!(claude.join(format!("session-env/{OTHER}")).exists());
}

#[test]
fn the_helper_refuses_anything_but_a_session_id() {
    let folder = tempfile::tempdir().unwrap();
    let claude = folder.path().join(".claude");
    touch(&claude.join("projects/p/x.jsonl"));
    for bad in [
        "../projects",
        "*",
        "",
        "6f1d2c3b-4a5e-4f60-8172-93a4b5c6d7e8/..",
    ] {
        let answer = helper(folder.path(), &["remove", bad]);
        assert_eq!(answer["error"], "usage", "{bad}");
    }
    assert!(claude.join("projects/p/x.jsonl").exists());
}

#[test]
fn stopping_without_holders_ends_nothing() {
    let folder = tempfile::tempdir().unwrap();
    touch(&folder.path().join(".claude/sessions/1.json"));
    let answer = helper(folder.path(), &["stop", SESSION]);
    assert_eq!(answer["stopped"], 0);
    assert_eq!(answer["left"], 0);
}

#[test]
fn commands_only_name_a_session_id() {
    let built = command("remove", SESSION).unwrap();
    assert!(built.starts_with("python3 -I -c '"));
    assert!(built.ends_with(&format!(" remove {SESSION}")));
    for bad in [
        "x; rm -rf ~",
        "../../etc",
        "6F1D2C3B-4A5E-4F60-8172-93A4B5C6D7E8 x",
        "",
    ] {
        assert!(command("remove", bad).is_err(), "{bad}");
    }
}

#[test]
fn reads_the_helpers_answers() {
    assert_eq!(
        parse::<StoppedConversation>(b"{\"stopped\":1,\"left\":0}\n", "x").unwrap(),
        StoppedConversation {
            stopped: 1,
            left: 0
        }
    );
    assert_eq!(
        parse::<RemovedConversationFiles>(b"{\"removed\":4,\"failed\":1}\n", "x").unwrap(),
        RemovedConversationFiles {
            removed: 4,
            failed: 1,
            ..RemovedConversationFiles::default()
        }
    );
    let failure = parse::<RemovedConversationFiles>(
        b"{\"removed\":0,\"failed\":1,\"kept\":0,\"failed_step\":\"file-history\",\"failed_error\":\"EACCES\"}\n",
        "x",
    )
    .unwrap();
    assert_eq!(failure.failed_step.as_deref(), Some("file-history"));
    assert_eq!(failure.failed_error.as_deref(), Some("EACCES"));
    let odd = parse::<RemovedConversationFiles>(
        b"{\"removed\":0,\"failed\":1,\"failed_step\":\"/home/u/.claude\",\"failed_error\":\"\"}\n",
        "x",
    )
    .unwrap();
    assert_eq!(odd.failed_step.as_deref(), Some("other"), "never a path");
    assert_eq!(odd.failed_error.as_deref(), Some("other"));
    assert!(parse::<RemovedConversationFiles>(b"{\"error\":\"usage\"}\n", "x").is_err());
    assert!(parse::<RemovedConversationFiles>(b"", "x").is_err());
}

/// Runs the helper with the files Linux would show at `stand_ins`' constants (`PROC`, `UTMP`,
/// `MOUNTINFO`) taken from where it names; the exit code and what it printed.
fn helper_with(home: &Path, stand_ins: &serde_json::Value, arguments: &[&str]) -> (bool, String) {
    const HARNESS: &str = "import json, sys\n\
        helper = {'__name__': 'conversation'}\n\
        exec(compile(sys.argv[1], 'conversation.py', 'exec'), helper)\n\
        helper.update(json.loads(sys.argv[2]))\n\
        helper['main'](sys.argv[3:])\n";
    let output = cm_platform::std_child_output(
        Command::new("python3")
            .arg("-I")
            .arg("-c")
            .arg(HARNESS)
            .arg(SCRIPT)
            .arg(stand_ins.to_string())
            .args(arguments)
            .env("HOME", home),
    )
    .unwrap();
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

/// Runs the helper with `proc` and `utmp` standing in for `/proc` and `/run/utmp`, as Linux
/// would show them; the exit code and what it printed.
fn helper_seeing(home: &Path, proc: &Path, utmp: &Path, arguments: &[&str]) -> (bool, String) {
    helper_with(
        home,
        &serde_json::json!({ "PROC": proc, "UTMP": utmp }),
        arguments,
    )
}

/// A process as `/proc` shows it: its command line, and how many seconds into the boot it
/// started (at 100 clock ticks a second).
fn process(proc: &Path, pid: u32, command: &str, started_s: u64) {
    let folder = proc.join(pid.to_string());
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("cmdline"), command.replace(' ', "\0")).unwrap();
    let ticks = started_s * 100;
    let before = vec!["0"; 18].join(" ");
    fs::write(
        folder.join("stat"),
        format!("{pid} (node (main)) S {before} {ticks} 0 0\n"),
    )
    .unwrap();
}

fn registration(home: &Path, pid: u32, session: &str, started_at_ms: u64) {
    let path = home.join(format!(".claude/sessions/{pid}.json"));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        path,
        format!(
            r#"{{"pid":{pid},"sessionId":"{session}","status":"busy","startedAt":{started_at_ms}}}"#
        ),
    )
    .unwrap();
}

/// A `utmp` with one boot record at `boot` (Unix seconds).
fn utmp(path: &Path, boot: i32) {
    let mut record = vec![0_u8; 384];
    record[..2].copy_from_slice(&2_i16.to_ne_bytes());
    record[340..344].copy_from_slice(&boot.to_ne_bytes());
    let mut other = vec![0_u8; 384];
    other[..2].copy_from_slice(&7_i16.to_ne_bytes());
    fs::write(path, [other, record].concat()).unwrap();
}

fn open_sessions(output: &str) -> Vec<(u64, String)> {
    output
        .lines()
        .map(|line| {
            let value: serde_json::Value = serde_json::from_str(line).unwrap();
            (
                value["pid"].as_u64().unwrap(),
                value["sessionId"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn a_registration_is_open_only_while_its_own_claude_code_runs() {
    const BOOT: i32 = 1_800_000_000;
    let folder = tempfile::tempdir().unwrap();
    let (home, proc, run) = (
        folder.path().join("home"),
        folder.path().join("proc"),
        folder.path().join("utmp"),
    );
    utmp(&run, BOOT);
    let boot_ms = u64::try_from(BOOT).unwrap() * 1000;
    // Registered 100 s into this boot by a process that started 90 s in: still it, even if
    // the clock was pushed forward since (nothing here reads the time now).
    process(&proc, 4100, "/home/u/.local/bin/claude --resume x", 90);
    registration(&home, 4100, SESSION, boot_ms + 100_000);
    // Left by the last boot; its number now belongs to another Claude Code.
    process(&proc, 4200, "claude", 30);
    registration(&home, 4200, OTHER, boot_ms - 3_600_000);
    // Its number now runs something else.
    process(&proc, 4300, "/usr/sbin/sshd -D", 95);
    registration(&home, 4300, OTHER, boot_ms + 100_000);
    // Its process is gone.
    registration(&home, 4400, OTHER, boot_ms + 100_000);

    let (is_ok, output) = helper_seeing(&home, &proc, &run, &["open"]);
    assert!(is_ok);
    assert_eq!(open_sessions(&output), [(4100, SESSION.to_owned())]);

    // Without a boot record only the command line can tell, and a doubtful one stays open.
    let (is_ok, output) = helper_seeing(&home, &proc, &folder.path().join("missing"), &["open"]);
    assert!(is_ok);
    assert_eq!(
        open_sessions(&output),
        [(4100, SESSION.to_owned()), (4200, OTHER.to_owned())]
    );

    // Ending goes by the same test: what is not open is not ended.
    let (is_ok, output) = helper_seeing(&home, &proc, &run, &["stop", OTHER]);
    assert!(is_ok);
    assert_eq!(output.trim(), r#"{"stopped":0,"left":0}"#);
}

/// A process `parent` started, as `/proc` shows it, with its kernel name.
fn child_process(proc: &Path, pid: u32, parent: u32, command: &str, name: &str) {
    let folder = proc.join(pid.to_string());
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("cmdline"), command.replace(' ', "\0")).unwrap();
    fs::write(folder.join("comm"), format!("{name}\n")).unwrap();
    let before = vec!["0"; 17].join(" ");
    fs::write(
        folder.join("stat"),
        format!("{pid} ({name}) S {parent} {before} 900 0 0\n"),
    )
    .unwrap();
}

/// What `open` printed, by process: whether each is marked as Claude Desktop's.
fn desktop_marks(output: &str) -> Vec<(u64, bool)> {
    output
        .lines()
        .map(|line| {
            let value: serde_json::Value = serde_json::from_str(line).unwrap();
            let registered = cm_conversations::registered(line.as_bytes()).unwrap();
            assert_eq!(
                value.get(cm_conversations::DESKTOP_KEY).is_some(),
                registered.desktop
            );
            (value["pid"].as_u64().unwrap(), registered.desktop)
        })
        .collect()
}

#[test]
fn claude_code_that_claude_desktop_runs_is_marked() {
    let folder = tempfile::tempdir().unwrap();
    let (home, proc) = (folder.path().join("home"), folder.path().join("proc"));
    let missing = folder.path().join("missing");
    // Claude Desktop under the display program, and the Claude Code its Code tab downloaded
    // for itself, started by one of its Electron processes.
    child_process(
        &proc,
        300,
        1,
        "/usr/local/libexec/cm/cm-desktop-display session",
        "cm-desktop-disp",
    );
    child_process(
        &proc,
        310,
        300,
        "/usr/lib/claude-desktop/claude-desktop --ozone-platform=wayland",
        "claude-desktop",
    );
    child_process(
        &proc,
        320,
        310,
        "/usr/lib/claude-desktop/claude-desktop --type=utility",
        "claude-desktop",
    );
    child_process(
        &proc,
        4242,
        320,
        "/home/u/.config/Claude/claude-code/2.1.330/claude --output-format stream-json",
        "claude",
    );
    registration(&home, 4242, SESSION, 1);
    // The same version found elsewhere: still Claude Desktop's when Claude Desktop started it.
    child_process(&proc, 4243, 310, "/opt/claude/claude --resume x", "claude");
    registration(&home, 4243, OTHER, 1);
    // A terminal's Claude Code under sshd is not.
    child_process(&proc, 200, 1, "/usr/sbin/sshd -D", "sshd");
    child_process(&proc, 210, 200, "bash -l", "bash");
    child_process(&proc, 4300, 210, "/home/u/.local/bin/claude", "claude");
    registration(&home, 4300, OTHER, 1);
    let (is_ok, output) = helper_seeing(&home, &proc, &missing, &["open"]);
    assert!(is_ok);
    assert_eq!(
        desktop_marks(&output),
        [(4242, true), (4243, true), (4300, false)]
    );

    // Its copy of Claude Code is Claude Desktop's even once its parent is gone, and a
    // registration that names Claude Desktop as its entry point is taken at its word.
    let (home, proc) = (folder.path().join("home2"), folder.path().join("proc2"));
    child_process(
        &proc,
        5000,
        1,
        "/home/u/.config/Claude/claude-code/2.1.330/claude",
        "claude",
    );
    registration(&home, 5000, SESSION, 1);
    child_process(
        &proc,
        5002,
        1,
        "/home/u/.config/Claude-3p/claude-code/2.1.330/claude",
        "claude",
    );
    registration(&home, 5002, SESSION, 1);
    child_process(&proc, 5001, 1, "/home/u/.local/bin/claude", "claude");
    let path = home.join(".claude/sessions/5001.json");
    fs::write(
        &path,
        format!(
            r#"{{"pid":5001,"sessionId":"{OTHER}","status":"idle","entrypoint":"claude-desktop"}}"#
        ),
    )
    .unwrap();
    let (is_ok, output) = helper_seeing(&home, &proc, &missing, &["open"]);
    assert!(is_ok);
    assert_eq!(
        desktop_marks(&output),
        [(5000, true), (5001, true), (5002, true)]
    );
}

/// Runs the helper with `proc` standing in for `/proc`: ending a process removes it there, and
/// never signals a real one.
fn helper_ending(home: &Path, proc: &Path, arguments: &[&str]) -> serde_json::Value {
    const HARNESS: &str = "import shutil, sys\n\
        script, proc = sys.argv[1:3]\n\
        helper = {'__name__': 'conversation'}\n\
        exec(compile(script, 'conversation.py', 'exec'), helper)\n\
        def end(pids, number):\n\
        \x20   for pid in pids:\n\
        \x20       shutil.rmtree(f'{proc}/{pid}')\n\
        helper.update(PROC=proc, UTMP=f'{proc}/utmp', signal_all=end)\n\
        helper['main'](sys.argv[3:])\n";
    let output = cm_platform::std_child_output(
        Command::new("python3")
            .arg("-I")
            .arg("-c")
            .arg(HARNESS)
            .arg(SCRIPT)
            .arg(proc)
            .args(arguments)
            .env("HOME", home),
    )
    .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn letting_go_leaves_the_claude_code_of_claude_desktop() {
    let folder = tempfile::tempdir().unwrap();
    let (home, proc) = (folder.path().join("home"), folder.path().join("proc"));
    child_process(
        &proc,
        4242,
        1,
        "/home/u/.config/Claude/claude-code/2.1.330/claude",
        "claude",
    );
    registration(&home, 4242, SESSION, 1);
    for (pid, session) in [(4300, SESSION), (4301, SESSION), (4302, OTHER)] {
        child_process(&proc, pid, 1, "/home/u/.local/bin/claude", "claude");
        registration(&home, pid, session, 1);
    }
    let runs = |pid: u32| proc.join(pid.to_string()).exists();

    let answer = helper_ending(&home, &proc, &["release", SESSION]);
    assert_eq!(answer, serde_json::json!({"stopped": 2, "left": 0}));
    assert_eq!(
        [4242, 4300, 4301, 4302].map(runs),
        [true, false, false, true]
    );
    let answer = helper_ending(&home, &proc, &["release", SESSION]);
    assert_eq!(answer, serde_json::json!({"stopped": 0, "left": 0}));

    let answer = helper_ending(&home, &proc, &["stop", SESSION]);
    assert_eq!(answer, serde_json::json!({"stopped": 1, "left": 0}));
    assert!(!runs(4242), "a delete ends that one too");
}

#[cfg(unix)]
#[test]
fn registrations_that_cannot_be_read_are_not_taken_for_none() {
    use std::os::unix::fs::PermissionsExt;

    let folder = tempfile::tempdir().unwrap();
    let home = folder.path().join("home");
    let (proc, run) = (folder.path().join("proc"), folder.path().join("utmp"));
    let (is_ok, output) = helper_seeing(&home, &proc, &run, &["open"]);
    assert!(is_ok, "no sessions folder: nothing is open");
    assert!(output.is_empty());
    registration(&home, 4100, SESSION, 1);
    let sessions = home.join(".claude/sessions");
    fs::set_permissions(&sessions, fs::Permissions::from_mode(0o000)).unwrap();
    let (is_ok, output) = helper_seeing(&home, &proc, &run, &["open"]);
    fs::set_permissions(&sessions, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(!is_ok, "an unreadable folder is an error: {output}");
}

#[cfg(unix)]
#[test]
fn a_failure_leaves_the_records_so_deleting_again_finishes() {
    use std::os::unix::fs::PermissionsExt;

    let folder = tempfile::tempdir().unwrap();
    let home = folder.path();
    let claude = home.join(".claude");
    let record = claude.join(format!("projects/-home-george-app/{SESSION}.jsonl"));
    touch(&record);
    let locked = claude.join(format!("file-history/{SESSION}/locked"));
    touch(&locked.join("abc@v1"));
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o500)).unwrap();

    let answer = helper(home, &["remove", SESSION]);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(answer["failed"], 1, "{answer}");
    assert_eq!(answer["failed_step"], "file-history", "{answer}");
    assert_eq!(answer["failed_error"], "EACCES", "{answer}");
    assert!(
        record.exists(),
        "the record stays while the rest could not go"
    );

    let answer = helper(home, &["remove", SESSION]);
    assert_eq!(answer["failed"], 0, "{answer}");
    assert!(!record.exists());
}

/// A record the conversation view refuses to delete (`EPERM`, as an immutable file gives on
/// a Mac) is left for this computer to remove, not counted as a failure.
#[cfg(target_os = "macos")]
#[test]
fn a_record_the_view_keeps_is_left_for_this_computer() {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path();
    let record = home.join(format!(".claude/projects/-Users-me-app/{SESSION}.jsonl"));
    touch(&record);
    let flagged = |flag: &str| {
        let output =
            cm_platform::std_child_output(Command::new("chflags").arg(flag).arg(&record)).unwrap();
        assert!(output.status.success());
    };
    flagged("uchg");
    let answer = helper(home, &["remove", SESSION]);
    flagged("nouchg");
    assert_eq!(answer["failed"], 0, "{answer}");
    assert_eq!(answer["kept"], 1, "{answer}");
    assert!(record.exists());
}

/// The view refuses to delete subagents' records in the library too: the conversation's folder
/// is left for this computer to remove with its main record, and the rest goes.
#[cfg(target_os = "macos")]
#[test]
fn a_folder_the_view_keeps_is_left_for_this_computer() {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path();
    let claude = home.join(".claude");
    let project = claude.join("projects/-Users-me-app");
    let record = project.join(format!("{SESSION}.jsonl"));
    let subagent = project.join(format!("{SESSION}/subagents/agent-1.jsonl"));
    let checkpoint = claude.join(format!("file-history/{SESSION}/abc@v1"));
    for path in [&record, &subagent, &checkpoint] {
        touch(path);
    }
    let flagged = |flag: &str| {
        for path in [&record, &subagent] {
            let output =
                cm_platform::std_child_output(Command::new("chflags").arg(flag).arg(path)).unwrap();
            assert!(output.status.success());
        }
    };
    flagged("uchg");
    let answer = helper(home, &["remove", SESSION]);
    flagged("nouchg");
    assert_eq!(answer["failed"], 0, "{answer}");
    assert_eq!(answer["kept"], 2, "{answer}");
    assert_eq!(answer["removed"], 1, "{answer}");
    assert!(answer.get("failed_step").is_none(), "{answer}");
    assert!(!claude.join(format!("file-history/{SESSION}")).exists());
    assert!(record.exists() && subagent.exists());
}

/// A conversation in a library project folder whose record and subagent's record cannot be
/// deleted (`EACCES`), as a Windows computer's view refuses them over sshfs, and a checkpoint
/// that can; the two folders that refuse.
#[cfg(unix)]
fn refused_conversation(claude: &Path) -> [std::path::PathBuf; 2] {
    let project = claude.join("projects/-mnt-cm-host-c-Users-me-app");
    let subagents = project.join(format!("{SESSION}/subagents"));
    for path in [
        project.join(format!("{SESSION}.jsonl")),
        subagents.join("agent-1.jsonl"),
        claude.join(format!("file-history/{SESSION}/abc@v1")),
    ] {
        touch(&path);
    }
    let folders = [project, subagents];
    set_writable(&folders, false);
    folders
}

#[cfg(unix)]
fn set_writable(folders: &[std::path::PathBuf], is_writable: bool) {
    use std::os::unix::fs::PermissionsExt;

    let mode = if is_writable { 0o700 } else { 0o500 };
    for folder in folders {
        fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
    }
}

/// A `/proc/self/mountinfo` in `at` with `folder`'s device mounted from `filesystem` `source`.
#[cfg(unix)]
fn mountinfo(at: &Path, folder: &Path, filesystem: &str, source: &str) -> std::path::PathBuf {
    // The device as the helper writes it, which differs between macOS and Linux.
    let output = cm_platform::std_child_output(
        Command::new("python3")
            .arg("-I")
            .arg("-c")
            .arg("import os, sys; d = os.lstat(sys.argv[1]).st_dev; print(f'{os.major(d)}:{os.minor(d)}')")
            .arg(folder),
    )
    .unwrap();
    assert!(output.status.success());
    let device = String::from_utf8(output.stdout).unwrap();
    let path = at.join("mountinfo");
    fs::write(
        &path,
        format!(
            "22 1 254:1 / / rw,relatime shared:1 - ext4 /dev/vda1 rw,errors=remount-ro\n\
             40 22 0:0 / /mnt/cm rw,nosuid,nodev,relatime shared:20 - fuse.sshfs cm:/ rw,allow_other\n\
             41 22 {} /conversations /home/u/.claude/projects rw,nosuid,relatime shared:20 master:7 - {filesystem} {source} rw\n",
            device.trim()
        ),
    )
    .unwrap();
    path
}

/// Removes `SESSION` with `mounts` as the helper's mountinfo; its answer.
#[cfg(unix)]
fn remove_mounted(home: &Path, mounts: &Path) -> serde_json::Value {
    let (is_ok, output) = helper_with(
        home,
        &serde_json::json!({ "MOUNTINFO": mounts }),
        &["remove", SESSION],
    );
    assert!(is_ok, "{output}");
    serde_json::from_str(&output).unwrap()
}

/// Over a Windows computer's share, sshfs reports the view's refusal as `EACCES`: those
/// records are left for this computer to remove, as `EPERM` ones are on a Mac.
#[cfg(unix)]
#[test]
fn a_refusal_through_a_windows_share_is_left_for_this_computer() {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path().join("home");
    let claude = home.join(".claude");
    let refusing = refused_conversation(&claude);
    let mounts = mountinfo(folder.path(), &refusing[0], "fuse.sshfs", "cm:/");

    let answer = remove_mounted(&home, &mounts);
    set_writable(&refusing, true);
    assert_eq!(answer["failed"], 0, "{answer}");
    assert_eq!(answer["kept"], 2, "{answer}");
    assert_eq!(answer["removed"], 1, "{answer}");
    assert!(answer.get("failed_step").is_none(), "{answer}");
    assert!(!claude.join(format!("file-history/{SESSION}")).exists());
    assert!(refusing[0].join(format!("{SESSION}.jsonl")).exists());
    assert!(refusing[1].join("agent-1.jsonl").exists());
}

/// `EACCES` on Linux's own disk, or on a share that is not this computer's, is a failure: the
/// records are not even tried, so deleting again finishes.
#[cfg(unix)]
#[test]
fn a_refusal_anywhere_else_is_a_failure() {
    for (filesystem, source) in [("ext4", "/dev/vda2"), ("fuse.sshfs", "me@elsewhere:/")] {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path().join("home");
        let refusing = refused_conversation(&home.join(".claude"));
        let mounts = mountinfo(folder.path(), &refusing[0], filesystem, source);

        let answer = remove_mounted(&home, &mounts);
        set_writable(&refusing, true);
        assert_eq!(answer["failed"], 1, "{source}: {answer}");
        assert_eq!(answer["kept"], 0, "{source}: {answer}");
        assert_eq!(answer["failed_step"], "projects", "{source}: {answer}");
        assert_eq!(answer["failed_error"], "EACCES", "{source}: {answer}");
        assert!(refusing[0].join(format!("{SESSION}.jsonl")).exists());
    }
}
