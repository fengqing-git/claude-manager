//! Our files in Linux, and our launcher as `/bin/sh` runs it.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::{Command, Stdio};

use super::LAUNCHER;
use super::files::write_script;
use super::test_linux::{Linux, mode, put, reason, said};
use crate::codex::install_tests::package::{place, program};

const TERMINAL: &str = "/usr/local/bin/agy";
const SETTINGS: &str = "/usr/local/libexec/cm/agy-settings";
const PLUGIN: &str = "/usr/local/libexec/cm/agy-plugin";
const MCP: &str = "/usr/local/libexec/cm/agy-mcp";
const GUARD: &str = "/usr/local/libexec/cm/agy-guard";
const GUARD_PROGRAM: &str = "/usr/local/libexec/cm/agy-guard.py";
const SHELL: &str = "/usr/local/libexec/cm/agy-shell";
const ALL: [&str; 8] = [
    LAUNCHER,
    TERMINAL,
    SETTINGS,
    PLUGIN,
    MCP,
    GUARD,
    GUARD_PROGRAM,
    SHELL,
];
const KEY: &str = "/var/lib/cm/agy/key";
const VERSION: &str = "1.6.6";
const OLD: &str = "1.6.2";
const ALWAYS: &str = "AGY_CLI_DISABLE_AUTO_UPDATE=true\nAGY_CLI_FORCE_FILE_TOKEN_STORAGE=true\n";

fn with_files(version: &str) -> Linux {
    let linux = Linux::new();
    linux.has(version);
    put_files(&linux);
    linux
}

/// What the script says at its end.
fn put_files(linux: &Linux) -> String {
    let output = linux.run(&write_script(&linux.root(), VERSION), "");
    assert!(output.status.success(), "{output:?}");
    said(&output)
}

/// What agy said of how it was started, without its number.
fn started(linux: &Linux, words: &[&str], more: &[(&str, &str)]) -> String {
    let output = linux.start(LAUNCHER, words, more);
    assert!(output.status.success(), "{output:?}");
    let said = said(&output);
    said.split_once('\n').unwrap().1.to_owned()
}

#[test]
fn the_files_are_put_in_place_once_and_then_left_alone() {
    let linux = Linux::new();
    assert_eq!(put_files(&linux), "missing\n");
    linux.has(VERSION);
    assert_eq!(put_files(&linux), "installed 1.6.6\n");
    let inode = |path| {
        use std::os::unix::fs::MetadataExt as _;
        fs::metadata(linux.path(path)).unwrap().ino()
    };
    let before = ALL.map(inode);
    for path in ALL {
        assert_eq!(mode(&linux.path(path)), 0o755, "{path}");
    }
    put_files(&linux);
    assert_eq!(ALL.map(inode), before);
}

#[test]
fn an_agy_that_somebody_else_put_there_stays() {
    let linux = Linux::new();
    linux.write(TERMINAL, "#!/bin/sh\nexec mine\n");
    linux.has(VERSION);
    let output = linux.run(&write_script(&linux.root(), VERSION), "");
    assert_eq!(said(&output), "installed 1.6.6\n");
    assert!(reason(&output).starts_with(TERMINAL), "{output:?}");
    let theirs = fs::read_to_string(linux.path(TERMINAL)).unwrap();
    assert_eq!(theirs, "#!/bin/sh\nexec mine\n");
    // The app does not go by that one.
    assert!(started(&linux, &["acp"], &[]).starts_with("word acp\n"));
}

#[test]
fn an_earlier_release_goes_once_nothing_runs_from_it() {
    let linux = with_files(OLD);
    let releases = linux.path("/usr/local/lib/cm/agy");
    // The new one is only being put in place.
    put(&releases.join(VERSION).join("agy"), "half");
    assert_eq!(put_files(&linux), "installed 1.6.2\n");
    assert!(releases.join(VERSION).exists());

    linux.has(VERSION);
    let runs = linux.path("/proc/4711/exe");
    fs::create_dir_all(runs.parent().unwrap()).unwrap();
    symlink(releases.join(OLD).join("agy"), &runs).unwrap();
    assert_eq!(put_files(&linux), "installed 1.6.6\n");
    assert!(releases.join(OLD).join("agy").exists());

    fs::remove_file(runs).unwrap();
    assert_eq!(put_files(&linux), "installed 1.6.6\n");
    assert!(!releases.join(OLD).exists());
    assert!(releases.join(VERSION).join("agy").exists());
}

#[test]
fn a_script_cut_short_does_nothing() {
    let linux = Linux::new();
    let script = write_script(&linux.root(), VERSION);
    let before = fs::read_dir(linux.root()).unwrap().count();
    for end in ["put '", "offer '", "finish_agy\n}", "}\n"] {
        linux.run(&script[..script.rfind(end).unwrap()], "");
        assert_eq!(fs::read_dir(linux.root()).unwrap().count(), before, "{end}");
    }
}

#[test]
fn it_becomes_the_official_program_with_the_same_words() {
    let linux = with_files(VERSION);
    let words = ["-p", "it's \"one\" $HOME *", "", "--x=y"];
    let expected = "word -p\nword it's \"one\" $HOME *\nword \nword --x=y\n";
    assert_eq!(started(&linux, &words, &[]), format!("{expected}{ALWAYS}"));

    let mut command = std::process::Command::new(linux.path(LAUNCHER));
    command.stdout(std::process::Stdio::piped());
    let child = cm_platform::spawn_std_child(&mut command).unwrap();
    let pid = format!("pid {}\n", child.id());
    assert!(said(&child.wait_with_output().unwrap()).starts_with(&pid));
}

#[test]
fn only_what_is_kept_is_handed_to_it() {
    let left = [
        ("GEMINI_API_KEY", "somebody-elses"),
        ("GOOGLE_GEMINI_BASE_URL", "https://elsewhere.example.com"),
        ("AGY_CLI_DISABLE_AUTO_UPDATE", "false"),
    ];
    let linux = with_files(VERSION);
    assert_eq!(started(&linux, &[], &left), ALWAYS);

    linux.write(KEY, "key=made-up-key\nend\n");
    // As long as agy goes by a Google account, every command it runs would have it for nothing.
    for settings in [
        "{}",
        "{\"modelProvider\": null}",
        "{\"modelProvider\": \"\"}",
        "{,",
    ] {
        put(&linux.records("settings.json"), settings);
        assert_eq!(started(&linux, &[], &left), ALWAYS, "{settings}");
    }
    put(
        &linux.records("settings.json"),
        "{\"modelProvider\": \"gemini\"}",
    );
    let expected = format!("{ALWAYS}GEMINI_API_KEY=made-up-key\n");
    assert_eq!(started(&linux, &[], &left), expected);

    linux.write(
        KEY,
        "key=made=up\nbase=https://gateway.example.com/a\nhost=gateway.example.com\nend\n",
    );
    let expected = format!(
        "{ALWAYS}GEMINI_API_KEY=made=up\nGOOGLE_GEMINI_BASE_URL=https://gateway.example.com/a\n"
    );
    assert_eq!(started(&linux, &[], &left), expected);
}

#[test]
fn acp_waits_for_settings_that_can_be_read() {
    let linux = with_files(VERSION);
    let settings = linux.records("settings.json");
    for fine in ["{}", "{\"modelProvider\": \"gemini\", \"mine\": [1]}\n"] {
        put(&settings, fine);
        assert!(started(&linux, &["acp"], &[]).starts_with("word acp\n"));
    }
    put(&settings, "{\"modelProvider\": \"gemini\",,}");
    let output = linux.start(LAUNCHER, &["acp"], &[]);
    assert_eq!(output.status.code(), Some(78), "{output:?}");
    assert_eq!(said(&output), "");
    let expected = format!(
        "agy cannot read {}: line 1, column 28: ",
        settings.display()
    );
    assert!(reason(&output).starts_with(&expected), "{output:?}");
    // One list that is none, and agy drops the rules that forbid as well.
    put(
        &settings,
        "{\"permissions\": {\"allow\": \"command(ls)\", \"deny\": [\"command(rm)\"]}}",
    );
    let output = linux.start(LAUNCHER, &["acp"], &[]);
    assert_eq!(output.status.code(), Some(78), "{output:?}");
    assert!(reason(&output).contains("permissions.allow is not a list"));
    // In a terminal agy says so itself.
    assert!(started(&linux, &[], &[]).starts_with("AGY"));
}

#[test]
fn without_a_release_it_says_so() {
    let linux = Linux::new();
    put_files(&linux);
    let output = linux.start(LAUNCHER, &["acp"], &[]);
    assert_eq!(output.status.code(), Some(127), "{output:?}");
    assert_eq!(reason(&output), "agy is not installed yet");
}

/// By a stand-in for `systemd-run`, which says what it is to run, and runs it.
#[test]
fn a_command_of_agys_goes_where_claudes_go_and_stays_the_same_process() {
    let linux = with_files(VERSION);
    let runs = concat!(
        "bash -c 'echo $$ $PPID; echo \"$0 $# [$BASH_ENV$CM_AGY_BASH_ENV]\"; bash -c \"echo inner\"; exit 7' >\"$1\" &\n",
        "wait $!\necho \"$? $! $$\"\n",
    );
    place(
        &linux.path("/usr/local/lib/cm/agy/1.6.6/agy"),
        &program(runs),
    );
    let wraps =
        "echo \"$*\" >>\"$CM_TOLD\"\nwhile [ \"$1\" != -- ]; do shift; done\nshift\nexec \"$@\"\n";
    place(&linux.folder().join("bin/systemd-run"), &program(wraps));
    // A socket's path has to be short.
    let runtime = tempfile::tempdir_in("/tmp").unwrap();
    fs::create_dir(runtime.path().join("systemd")).unwrap();
    let private = runtime.path().join("systemd/private");
    let _manager = std::os::unix::net::UnixListener::bind(&private).unwrap();
    let theirs = runtime.path().join("theirs");
    fs::write(&theirs, "echo theirs\n").unwrap();

    let (told, heard) = (runtime.path().join("told"), runtime.path().join("heard"));
    // What the command says, and what `systemd-run` was told.
    let run = |more: &[(&str, &Path)]| {
        let _ = fs::remove_file(&told);
        let more: Vec<(&str, &str)> = [("CM_TOLD", told.as_path())]
            .iter()
            .chain(more)
            .map(|&(name, path)| (name, path.to_str().unwrap()))
            .collect();
        let output = linux.start(LAUNCHER, &[heard.to_str().unwrap()], &more);
        let ended = said(&output);
        let own = ended
            .strip_prefix("7 ")
            .expect("it ends as the command does");
        let heard = fs::read_to_string(&heard).unwrap();
        // The process that agy started, and agy its parent.
        let (words, is_it): (Vec<&str>, Vec<bool>) = heard
            .split_inclusive('\n')
            .map(|line| (line, line == own))
            .unzip();
        assert_eq!(
            is_it.iter().filter(|&&is_it| is_it).count(),
            1,
            "{output:?}"
        );
        let words = words.into_iter().filter(|&line| line != own).collect();
        let told = fs::read_to_string(&told).unwrap_or_default();
        (words, told)
    };
    let managed = ("XDG_RUNTIME_DIR", runtime.path());
    let nobody = ("XDG_RUNTIME_DIR", Path::new("/nonexistent"));

    let (heard, told): (String, String) = run(&[managed]);
    assert_eq!(heard, "bash 0 []\ninner\n");
    let wrapped = concat!(
        "--user --scope --quiet --collect --property=OOMPolicy=continue ",
        "--slice=cm-commands.slice -- ",
    );
    assert!(told.starts_with(wrapped), "{told}");
    // Once: what the command starts is in there with it.
    assert_eq!(told.lines().count(), 1, "{told}");
    // Without the user's service manager it runs all the same.
    let expected = ("bash 0 []\ninner\n".to_owned(), String::new());
    assert_eq!(run(&[nobody]), expected);

    // Whoever has a file of their own for this still has it, once for each shell.
    let own = ("BASH_ENV", theirs.as_path());
    let expected = format!("theirs\nbash 0 [{}]\ntheirs\ninner\n", theirs.display());
    assert_eq!(run(&[managed, own]).0, expected);
    assert_eq!(run(&[nobody, own]), (expected, String::new()));
}

/// By a stand-in for the bridge, which says where it was started and whose it is.
#[test]
fn a_server_of_the_plugin_starts_where_agy_works_and_knows_whose_it_is() {
    if !Path::new("/proc/self/cwd").exists() {
        // Only Linux tells where another program works.
        return;
    }
    let linux = Linux::new();
    put_files(&linux);
    let tells = "pwd\nprintf '%s\\n' \"$*\"\nenv | grep -E '^(CM_CONVERSATION|CLAUDE_CODE_SESSION_ID|GEMINI)' | sort\n";
    place(&linux.path("/usr/local/libexec/cm/cm-mcp"), &program(tells));
    let work = linux.home().join("a project");
    fs::create_dir(&work).unwrap();
    let started = |chat: Option<&str>| {
        // As agy does: it works in the project, and starts the server in the plugin's folder.
        let agy = "import subprocess, sys\nsubprocess.run([sys.argv[1], 'builtin:host'], cwd='/')";
        let mut command = Command::new("python3");
        command
            .args(["-I", "-c", agy])
            .arg(linux.path(MCP))
            .current_dir(&work)
            .env("HOME", linux.home())
            .env("GEMINI_API_KEY", "made-up")
            .env(
                "CLAUDE_CODE_SESSION_ID",
                "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b",
            )
            .env("CM_CONVERSATION", "any")
            .env_remove("CM_AGY_CHAT")
            .stdout(Stdio::piped());
        if let Some(chat) = chat {
            command.env("CM_AGY_CHAT", chat);
        }
        let child = cm_platform::spawn_std_child(&mut command).unwrap();
        said(&child.wait_with_output().unwrap())
    };
    let work = work.canonicalize().unwrap();
    let place = format!("{}\nconnect builtin:host\n", work.display());
    assert_eq!(started(None), place);
    assert_eq!(
        started(Some("0f4e2c1a7b3d4e5f8a9b1c2d3e4f5a6b")),
        format!("{place}CM_CONVERSATION=0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b\n")
    );
    // The app writes none of these there.
    for odd in ["0f4e2c1a", "../../etc", "0F4E2C1A7B3D4E5F8A9B1C2D3E4F5A6B"] {
        assert!(!started(Some(odd)).contains("4e2c"), "{odd}");
    }
}
