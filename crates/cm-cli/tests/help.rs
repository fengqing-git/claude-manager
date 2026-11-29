//! Help, completions, and `cm doctor` in the language the user picked.
#![allow(clippy::unwrap_used)]

#[cfg(unix)]
mod common;

#[cfg(unix)]
use std::time::Duration;

#[cfg(unix)]
use cm_model::LanguagePreference;
#[cfg(unix)]
use cm_proto::PreferencesPatch;
#[cfg(unix)]
use cm_proto::method;
#[cfg(unix)]
use common::TestDaemon;

#[cfg(unix)]
const STEP: Duration = Duration::from_millis(10);

#[cfg(unix)]
async fn pick_language(daemon: &TestDaemon, language: LanguagePreference) {
    daemon
        .client()
        .await
        .call::<method::PrefsUpdate>(PreferencesPatch {
            language: Some(language),
            ..PreferencesPatch::default()
        })
        .await
        .unwrap();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn help_follows_the_language_picked_while_the_daemon_runs() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    for (language, expected) in [
        (LanguagePreference::En, "Usage: cm"),
        (LanguagePreference::ZhTw, "用法：cm"),
    ] {
        pick_language(&daemon, language).await;
        let mut command = daemon.cm(project.path());
        command.args(["shortcuts", "--help"]);
        let result = output(command).await;
        assert_eq!(result.status.code(), Some(0));
        let stdout = String::from_utf8_lossy(&result.stdout);
        assert!(stdout.contains(expected), "{stdout}");
    }
    daemon.stop().await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn completions_are_generated_for_each_shell() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    for (shell, marker) in [
        ("zsh", "#compdef cm"),
        ("bash", "_cm()"),
        ("fish", "complete -c cm"),
    ] {
        let mut command = daemon.cm(project.path());
        command.args(["completions", shell]);
        let result = output(command).await;
        assert_eq!(result.status.code(), Some(0), "{shell}");
        let script = String::from_utf8_lossy(&result.stdout);
        assert!(script.contains(marker), "{shell}: {script}");
        assert!(script.contains("shortcuts"), "{shell}");
    }
    daemon.stop().await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn doctor_speaks_both_languages_and_suggests_fixes() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    std::fs::write(daemon.home().join(".zshrc"), "").unwrap();
    for (language, ok, fix) in [
        (
            LanguagePreference::En,
            "✓ The background service is running",
            "Fix: cm shortcuts install",
        ),
        (
            LanguagePreference::ZhTw,
            "✓ 背景服務正在執行",
            "修正：cm shortcuts install",
        ),
    ] {
        pick_language(&daemon, language).await;
        let mut command = daemon.cm(project.path());
        command.arg("doctor");
        let result = output(command).await;
        let stdout = String::from_utf8_lossy(&result.stdout);
        assert!(stdout.contains(ok), "{stdout}");
        assert!(stdout.contains(fix), "{stdout}");
    }

    let mut command = daemon.cm(project.path());
    command.args(["doctor", "--json"]);
    let result = output(command).await;
    let checks: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(checks[0]["id"], "daemon");
    assert_eq!(checks[0]["status"], "ok");
    assert!(checks[0]["message"].as_str().unwrap().contains("背景服務"));
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn doctor_without_a_daemon_says_so() {
    let dir = tempfile::TempDir::new().unwrap();
    let mut command = assert_cmd::Command::new(env!("CARGO_BIN_EXE_cm"));
    command
        .env("CM_HOME", dir.path())
        .env("CM_PROFILE", "dev")
        .env("CM_DAEMON_BIN", "/nonexistent/cm-daemon")
        .env("NO_COLOR", "1")
        .arg("doctor");
    let result = output(command).await;
    assert_eq!(result.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(stdout.contains("✗ "), "{stdout}");
    assert!(stdout.contains("cm daemon run --foreground"), "{stdout}");
}

async fn output(mut command: assert_cmd::Command) -> std::process::Output {
    tokio::task::spawn_blocking(move || command.output().unwrap())
        .await
        .unwrap()
}
