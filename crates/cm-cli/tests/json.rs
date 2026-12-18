//! `--json` of the folder, proxy, component and settings lists, against an in-process daemon.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use cm_model::{LanguagePreference, Preferences};
use cm_proto::{PreferencesPatch, method};
use common::{TestDaemon, output};
use serde_json::{Value, json};

const STEP: Duration = Duration::from_millis(10);
const SECRET: &str = "S3cret-pass";

async fn run(daemon: &TestDaemon, args: &[&str], input: &str) -> String {
    let mut command = daemon.cm(daemon.dir.path());
    command.args(args).write_stdin(input);
    let result = output(command).await;
    assert_eq!(result.status.code(), Some(0), "{args:?}: {result:?}");
    String::from_utf8(result.stdout).unwrap()
}

async fn list(daemon: &TestDaemon, args: &[&str]) -> Value {
    let stdout = run(daemon, &[args, &["list", "--json"]].concat(), "").await;
    serde_json::from_str(&stdout).unwrap_or_else(|error| panic!("{error}: {stdout}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn folders_say_who_sees_them_and_who_only_reads_them_in_any_language() {
    let (daemon, project) = TestDaemon::with_account(STEP).await;
    daemon
        .client()
        .await
        .call::<method::PrefsUpdate>(PreferencesPatch {
            language: Some(LanguagePreference::ZhCn),
            ..PreferencesPatch::default()
        })
        .await
        .unwrap();
    let account = list(&daemon, &[]).await[0]["instance"]["id"].clone();
    let path = project.path().canonicalize().unwrap();
    let path = path.to_str().unwrap();

    let folders = list(&daemon, &["folder"]).await;
    assert_eq!(folders.as_array().unwrap().len(), 1, "{folders}");
    assert!(folders[0]["id"].is_string(), "{folders}");
    assert_eq!(folders[0]["path"], path);
    assert_eq!(folders[0]["instances"], json!([account]));
    assert_eq!(folders[0]["readOnly"], json!([]));
    assert_eq!(folders[0]["state"], "ok");

    run(&daemon, &["folder", "read-only", path, "Test"], "").await;
    project.close().unwrap();
    let folders = list(&daemon, &["folder"]).await;
    assert_eq!(folders[0]["readOnly"], json!([account]));
    assert_eq!(folders[0]["state"], "missing");
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn proxies_say_that_they_have_a_password_but_not_which() {
    let (daemon, _project) = TestDaemon::with_account(STEP).await;
    let link = format!("socks5://alice:{SECRET}@127.0.0.1:1081\n");
    run(&daemon, &["proxy", "add", "linked", "--link", "-"], &link).await;

    let proxies = list(&daemon, &["proxy"]).await;
    assert_eq!(proxies.as_array().unwrap().len(), 2, "{proxies}");
    assert_eq!(proxies[0]["name"], "fake");
    assert_eq!(proxies[0]["host"], "127.0.0.1");
    assert_eq!(proxies[0]["port"], 1080);
    assert_eq!(proxies[0]["protocol"], "socks5");
    assert_eq!(proxies[0]["detail"], Value::Null);
    assert_eq!(proxies[0]["hasCredentials"], false);
    assert_eq!(proxies[1]["name"], "linked");
    assert_eq!(proxies[1]["hasCredentials"], true);
    let text = proxies.to_string();
    assert!(!text.contains(SECRET) && !text.contains("alice"), "{text}");
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn components_say_what_is_installed() {
    let daemon = TestDaemon::start(STEP).await;
    assert_eq!(
        list(&daemon, &["components"]).await,
        json!([{
            "id": "linux",
            "state": {"kind": "notInstalled"},
            "version": null,
            "sizeMib": null,
        }])
    );
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn settings_have_the_names_and_values_the_daemon_answers_with() {
    let (daemon, _project) = TestDaemon::with_account(STEP).await;
    run(&daemon, &["config", "set", "idle-stop-minutes", "45"], "").await;

    let settings = list(&daemon, &["config"]).await;
    assert_eq!(settings["language"], "en");
    assert_eq!(settings["idleStopMinutes"], 45);
    assert_eq!(settings["hideIconInBackground"], false);
    assert_eq!(settings["terminal"]["fontSize"], 12);
    assert_eq!(settings["defaultResources"]["memoryMib"], 4096);
    assert_eq!(settings["shortcuts"], Value::Null);
    let client = daemon.client().await;
    let answer = client.call::<method::PrefsGet>(()).await.unwrap();
    let printed: Preferences = serde_json::from_value(settings).unwrap();
    assert_eq!(printed, answer);
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lists_with_nothing_in_them_are_empty_arrays() {
    let daemon = TestDaemon::start(STEP).await;
    assert_eq!(list(&daemon, &["folder"]).await, json!([]));
    assert_eq!(list(&daemon, &["proxy"]).await, json!([]));
    daemon.stop().await;
}
