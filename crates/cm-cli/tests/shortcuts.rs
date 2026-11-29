//! Installing the terminal commands with the `cm` binary, then using them from a new login
//! shell. The shell runs with a temporary home folder, so the user's own startup files and
//! command folders are never touched.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use std::fs;
use std::path::Path;
use std::time::Duration;

use common::{TestDaemon, output};

const STEP: Duration = Duration::from_millis(10);
const DEV_BIN: &str = ".local/share/dev.zoe.claude-manager.dev/bin";

/// A new terminal window: an interactive login zsh in `cwd` with the temporary home.
fn new_terminal(daemon: &TestDaemon, cwd: &Path, script: &str) -> assert_cmd::Command {
    let mut command = assert_cmd::Command::new("/bin/zsh");
    command
        .current_dir(cwd)
        .env_clear()
        .env("HOME", daemon.home())
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .env("TERM", "dumb")
        .envs(daemon.env())
        .args(["-l", "-i", "-c", script]);
    command
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn installed_commands_run_in_a_new_terminal_and_uninstall_restores_zshrc() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let home = daemon.home();
    let zshrc = home.join(".zshrc");
    fs::write(&zshrc, "# my settings\nalias ll='ls -l'\n").unwrap();
    let original = fs::read(&zshrc).unwrap();

    let mut install = daemon.cm(project.path());
    install
        .env("HOME", &home)
        .args(["shortcuts", "install", "--add-to-path"]);
    let installed = output(install).await;
    let stdout = String::from_utf8_lossy(&installed.stdout);
    assert_eq!(installed.status.code(), Some(0), "{installed:?}");
    assert!(
        stdout.contains(&format!("Installed the terminal commands in ~/{DEV_BIN}.")),
        "{stdout}"
    );
    assert!(stdout.contains("PATH line added in ~/.zshrc"), "{stdout}");

    let terminal = new_terminal(
        &daemon,
        project.path(),
        "type -a claude1; claude1 -p 'say hi'",
    );
    let ran = output(terminal).await;
    let stdout = String::from_utf8_lossy(&ran.stdout);
    let link = home.join(DEV_BIN).join("claude1");
    assert!(
        stdout.contains(&format!("claude1 is {}", link.display())),
        "{stdout}\n{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    assert!(stdout.contains("fake claude -p say hi"), "{stdout}");

    let mut uninstall = daemon.cm(project.path());
    uninstall
        .env("HOME", &home)
        .args(["shortcuts", "uninstall"]);
    let removed = output(uninstall).await;
    assert_eq!(removed.status.code(), Some(0), "{removed:?}");
    assert_eq!(
        fs::read(&zshrc).unwrap(),
        original,
        "byte for byte as before"
    );
    assert!(fs::symlink_metadata(&link).is_err());
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn status_explains_what_shadows_a_command() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let home = daemon.home();
    fs::write(
        home.join(".zshrc"),
        format!("export PATH=\"$HOME/{DEV_BIN}:$PATH\"\nalias claude1='echo old tool'\n"),
    )
    .unwrap();
    let mut install = daemon.cm(project.path());
    install.env("HOME", &home).args(["shortcuts", "install"]);
    assert_eq!(output(install).await.status.code(), Some(0));

    let mut status = daemon.cm(project.path());
    status.env("HOME", &home).args(["shortcuts", "status"]);
    let result = output(status).await;
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(
        stdout.contains("New terminals find this folder in PATH."),
        "{stdout}"
    );
    assert!(stdout.contains("✓ cm"), "{stdout}");
    assert!(
        stdout.contains("⚠ claude1  an alias runs instead: echo old tool"),
        "{stdout}"
    );

    let mut json = daemon.cm(project.path());
    json.env("HOME", &home)
        .args(["shortcuts", "status", "--json"]);
    let result = output(json).await;
    let status: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(status["installed"], true);
    assert_eq!(status["commands"][1]["resolution"]["kind"], "alias");
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn conflicts_are_reported_with_the_file_in_the_way() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    let home = daemon.home();
    fs::write(home.join(".zshrc"), "").unwrap();
    let bin = home.join(DEV_BIN);
    fs::create_dir_all(&bin).unwrap();
    fs::write(bin.join("claude1"), "#!/bin/sh\necho old tool\n").unwrap();

    let mut install = daemon.cm(project.path());
    install.env("HOME", &home).args(["shortcuts", "install"]);
    let result = output(install).await;
    assert_eq!(result.status.code(), Some(125));
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stderr.contains(&format!(
            "The command claude1 already exists at ~/{DEV_BIN}/claude1"
        )),
        "{stderr}"
    );
    daemon.stop().await;
}
