//! Claude Code's fullscreen interface for `claude` started from a terminal, and the terminal
//! put back as it was: the fake Claude prints the `CLAUDE_CODE_*` variables it starts with.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use cm_proto::method;
use cm_proto::{InstancePatch, UpdateInstance};
use common::pty::Terminal;
use common::{TestDaemon, project_dir};

const STEP: Duration = Duration::from_millis(10);
const FULLSCREEN: &str = "CLAUDE_CODE_NO_FLICKER=1 fake claude hi";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claude_from_a_terminal_starts_fullscreen_unless_the_account_turned_it_off() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let terminal = Terminal::run(&daemon, project.path(), &["claude", "Test", "--", "hi"]);
    terminal.wait_for(FULLSCREEN).await;
    assert_eq!(terminal.exit_code().await, 0);

    let client = daemon.client().await;
    let view = client
        .call::<method::InstanceList>(())
        .await
        .unwrap()
        .remove(0);
    assert_eq!(view.instance.claude_options, ["fullscreen"]);
    client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: view.instance.id,
            patch: InstancePatch {
                claude_options: Some(Vec::new()),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();
    let terminal = Terminal::run(&daemon, project.path(), &["claude", "Test", "--", "hi"]);
    terminal.wait_for("fake claude hi").await;
    assert!(
        !terminal.text().contains("NO_FLICKER"),
        "{}",
        terminal.text()
    );
    assert_eq!(terminal.exit_code().await, 0);
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_persons_own_choice_and_tmux_control_mode_win() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let own = Terminal::run_with(
        &daemon,
        project.path(),
        &["claude", "Test", "--", "hi"],
        &[("CLAUDE_CODE_NO_FLICKER", "0")],
    );
    own.wait_for("CLAUDE_CODE_NO_FLICKER=0 fake claude hi")
        .await;
    assert_eq!(own.exit_code().await, 0);

    // A `tmux` that answers as iTerm2's integration does.
    let tools = tempfile::tempdir().unwrap();
    let tmux = tools.path().join("tmux");
    std::fs::write(&tmux, "#!/bin/sh\necho 1\n").unwrap();
    std::fs::set_permissions(&tmux, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:/usr/bin:/bin", tools.path().display());
    let integrated = Terminal::run_with(
        &daemon,
        project.path(),
        &["claude", "Test", "--", "hi"],
        &[
            ("TMUX", "/private/tmp/tmux-501/default,1,0"),
            ("PATH", &path),
        ],
    );
    integrated
        .wait_for("CLAUDE_CODE_NO_FLICKER=0 fake claude hi")
        .await;
    assert_eq!(integrated.exit_code().await, 0);

    std::fs::write(&tmux, "#!/bin/sh\necho 0\n").unwrap();
    let plain_tmux = Terminal::run_with(
        &daemon,
        project.path(),
        &["claude", "Test", "--", "hi"],
        &[
            ("TMUX", "/private/tmp/tmux-501/default,1,0"),
            ("PATH", &path),
        ],
    );
    plain_tmux.wait_for(FULLSCREEN).await;
    assert_eq!(plain_tmux.exit_code().await, 0);
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_question_about_sharing_is_taken_off_the_screen_once_the_session_opens() {
    let (daemon, _project) = TestDaemon::with_account(STEP).await;
    let elsewhere = project_dir();
    let mut terminal = Terminal::run(&daemon, elsewhere.path(), &["claude", "Test", "--", "hi"]);
    terminal.wait_for("[Y/n]").await;
    terminal.send(b"y\r");
    terminal.wait_for(FULLSCREEN).await;
    let text = terminal.text();
    // The question and its answer, which a long path wraps in 80 columns.
    let asked = text.find("\r\n").unwrap();
    let rows = text[..asked].chars().count().div_ceil(80);
    // To the first column, up those rows, then clear below (crossterm writes it so on Windows too).
    let erase = format!("\r\n\x1b[1G\x1b[{rows}A\x1b[J");
    assert!(
        text[asked..].starts_with(&erase),
        "{rows} rows not erased: {text:?}"
    );
    assert_eq!(terminal.exit_code().await, 0);
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn modes_a_program_left_on_are_turned_off_when_it_ends() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let script = r"printf 'left-on\033[?1049h\033[?1000h\033[?1006h'";
    let terminal = Terminal::run(
        &daemon,
        project.path(),
        &["shell", "Test", "--", "sh", "-c", script],
    );
    terminal.wait_for("\x1b[?1006l\x1b[?1000l\x1b[?1049l").await;
    assert_eq!(terminal.exit_code().await, 0);

    let tidy = Terminal::run(
        &daemon,
        project.path(),
        &[
            "shell",
            "Test",
            "--",
            "sh",
            "-c",
            r"printf 'tidy\033[?1049h\033[?1049l'",
        ],
    );
    let (code, text) = tidy.finish().await;
    assert_eq!(code, 0);
    assert!(text.contains("tidy"), "{text:?}");
    assert_eq!(text.matches("\x1b[?1049l").count(), 1, "{text:?}");
    daemon.stop().await;
}
