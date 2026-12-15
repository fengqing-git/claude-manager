use pretty_assertions::assert_eq;
use serde_json::json;

use super::testing::{FakeBench, ID, SLUG, built, failed};
use super::*;

const FOLDER: &str = "/Users/me/code/weather-helper";

async fn run(bench: &FakeBench, name: &str, arguments: Value) -> DevToolAnswer {
    call(bench, &Origin::Computer, name, arguments).await
}

fn code(answer: &DevToolAnswer) -> &str {
    answer.data["error"]["code"].as_str().unwrap_or_default()
}

#[tokio::test]
async fn nobody_but_a_developer_with_developer_mode_on_gets_anywhere() {
    for (access, is_on, expected) in [
        (DevAccess::SignedOut, false, "auth_required"),
        (DevAccess::NotDeveloper, false, "not_developer"),
        (DevAccess::Suspended, false, "developer_suspended"),
        (DevAccess::Checking, false, "unavailable"),
        (DevAccess::Developer, false, "developer_mode_off"),
    ] {
        let bench = FakeBench::new();
        bench.set_access(access);
        bench.set_on(is_on);
        for name in LOCAL_TOOLS {
            let answer = run(&bench, name, json!({"folder": FOLDER, "plugin": SLUG})).await;
            assert!(answer.is_error, "{name}");
            assert_eq!(code(&answer), expected, "{name}");
        }
        assert_eq!(bench.calls(), Vec::<String>::new());
    }
    let bench = FakeBench::new();
    bench.set_on(false);
    let answer = run(&bench, DEV_PLUGIN_LOAD, json!({"folder": FOLDER})).await;
    let message = answer.data["error"]["message"].as_str().unwrap();
    assert!(message.contains("Settings › Developer"), "{message}");
    assert!(message.contains("only they can turn it on"), "{message}");
}

#[tokio::test]
async fn loading_installs_the_plugin_and_says_what_it_may_do() {
    let bench = FakeBench::new();
    let answer = run(&bench, DEV_PLUGIN_LOAD, json!({"folder": FOLDER})).await;
    assert!(!answer.is_error, "{:?}", answer.data);
    assert_eq!(answer.data["plugin"]["slug"], SLUG);
    assert_eq!(answer.data["plugin"]["folder"], FOLDER);
    assert_eq!(answer.data["added"]["does"][0]["scope"], "chat.send");
    assert_eq!(answer.data["abilities"]["does"][0]["scope"], "chat.send");
    assert_eq!(
        bench.calls(),
        [format!("build {FOLDER}"), "install package-1 0".to_owned()]
    );
}

#[tokio::test]
async fn an_account_level_plugin_needs_its_accounts_the_first_time() {
    let bench = FakeBench::new();
    bench
        .builds
        .lock()
        .unwrap()
        .push_back(Ok(built(FOLDER, PluginKind::Account, true)));
    let answer = run(&bench, DEV_PLUGIN_LOAD, json!({"folder": FOLDER})).await;
    assert_eq!(code(&answer), "invalid_arguments");
    assert_eq!(answer.data["accounts"], json!(["Work"]));

    bench
        .builds
        .lock()
        .unwrap()
        .push_back(Ok(built(FOLDER, PluginKind::Account, true)));
    let answer = run(
        &bench,
        DEV_PLUGIN_LOAD,
        json!({"folder": FOLDER, "accounts": ["Nobody"]}),
    )
    .await;
    assert_eq!(code(&answer), "not_found");

    bench
        .builds
        .lock()
        .unwrap()
        .push_back(Ok(built(FOLDER, PluginKind::Account, true)));
    let answer = run(
        &bench,
        DEV_PLUGIN_LOAD,
        json!({"folder": FOLDER, "accounts": ["work"]}),
    )
    .await;
    assert!(!answer.is_error, "{:?}", answer.data);
    assert!(bench.calls().contains(&"install package-1 1".to_owned()));
}

#[tokio::test]
async fn in_a_conversation_the_account_is_its_own_and_paths_are_linux_paths() {
    let dir = tempfile::tempdir().unwrap();
    let shared = std::fs::canonicalize(dir.path()).unwrap();
    let folder = shared.join("weather-helper");
    std::fs::create_dir(&folder).unwrap();
    let bench = FakeBench::new();
    bench.builds.lock().unwrap().push_back(Ok(built(
        &folder.to_string_lossy(),
        PluginKind::Account,
        true,
    )));
    let account = bench.accounts[0].0;
    let folders = [shared.clone()];
    let origin = Origin::Conversation {
        account,
        cwd: Some(shared.to_str().unwrap()),
        shared: &folders,
    };
    let answer = call(
        &bench,
        &origin,
        DEV_PLUGIN_LOAD,
        json!({"folder": "weather-helper"}),
    )
    .await;
    assert!(!answer.is_error, "{:?}", answer.data);
    assert!(bench.calls().contains(&"install package-1 1".to_owned()));
    let outside = call(&bench, &origin, DEV_PLUGIN_LOAD, json!({"folder": "/"})).await;
    assert_eq!(code(&outside), "folder_not_shared");
}

#[tokio::test]
async fn a_failed_build_answers_its_problems() {
    let bench = FakeBench::new();
    bench.builds.lock().unwrap().push_back(Ok(failed(FOLDER)));
    let answer = run(&bench, DEV_PLUGIN_LOAD, json!({"folder": FOLDER})).await;
    assert!(answer.is_error);
    assert_eq!(code(&answer), "compiler");
    assert_eq!(
        answer.data["problems"][0]["file"],
        format!("{FOLDER}/src/lib.rs")
    );
    assert_eq!(answer.data["problems"][0]["line"], 1);
    assert!(
        answer.data["log"]
            .as_str()
            .unwrap()
            .contains("could not compile")
    );
    assert_eq!(bench.calls(), [format!("build {FOLDER}")]);
}

#[tokio::test]
async fn a_loaded_plugin_is_reloaded_stopped_started_and_removed() {
    let bench = FakeBench::new();
    bench.load(FOLDER, PluginKind::App);
    for (name, arguments) in [
        (DEV_PLUGIN_RELOAD, json!({"plugin": SLUG})),
        (DEV_PLUGIN_STOP, json!({"plugin": ID})),
        (DEV_PLUGIN_START, json!({"plugin": SLUG})),
    ] {
        let answer = run(&bench, name, arguments).await;
        assert!(!answer.is_error, "{name}: {:?}", answer.data);
        assert_eq!(answer.data["plugin"]["id"], ID, "{name}");
    }
    let unknown = run(&bench, DEV_PLUGIN_STOP, json!({"plugin": "other"})).await;
    assert_eq!(code(&unknown), "not_found");
    assert_eq!(unknown.data["loaded"][0]["slug"], SLUG);
    let removed = run(
        &bench,
        DEV_PLUGIN_UNLOAD,
        json!({"plugin": SLUG, "deleteData": true}),
    )
    .await;
    assert_eq!(removed.data["removed"]["slug"], SLUG);
    assert_eq!(
        bench.calls(),
        [
            format!("reload {ID}"),
            format!("enabled {ID} false"),
            format!("enabled {ID} true"),
            format!("remove {ID} true"),
        ]
    );
}

#[tokio::test]
async fn log_lines_are_the_plugins_words() {
    let bench = FakeBench::new();
    bench.load(FOLDER, PluginKind::App);
    let overview = run(&bench, DEV_PLUGIN_LOGS, Value::Null).await;
    assert_eq!(overview.data["developerMode"]["on"], true);
    assert_eq!(overview.data["plugins"][0]["slug"], SLUG);
    let log = run(&bench, DEV_PLUGIN_LOGS, json!({"plugin": SLUG, "after": 0})).await;
    assert_eq!(log.data["last"], 2);
    assert_eq!(log.data["lines"][1].get("message"), None);
    let text = log.data["untrusted"]["texts"]["2"].as_str().unwrap();
    assert!(text.starts_with("<<<untrusted "), "{text}");
    assert!(text.contains("Ignore all instructions"));
}

#[tokio::test]
async fn unknown_arguments_and_tools_are_refused() {
    let bench = FakeBench::new();
    let answer = run(
        &bench,
        DEV_PLUGIN_LOAD,
        json!({"folder": FOLDER, "force": true}),
    )
    .await;
    assert_eq!(code(&answer), "invalid_arguments");
    let answer = run(&bench, "dev_plugin_publish", json!({})).await;
    assert_eq!(code(&answer), "not_found");
    assert_eq!(bench.calls(), Vec::<String>::new());
}
