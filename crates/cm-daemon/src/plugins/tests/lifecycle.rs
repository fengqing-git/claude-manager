//! Starting, stopping and restarting plugins, with pretend programs.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use cm_plugin_channel::exports::{
    AttachKind, LIFECYCLE_START, LIFECYCLE_STOP, StartArgs, StartConfig, TOOLS_LIST,
};
use cm_plugin_channel::testing::{Answers, hello};
use cm_plugin_channel::{ExportError, ExportErrorCode, Invoke};
use cm_proto::{ErrorCode as DaemonCode, PluginGrantEnd, PluginUiCall};
use serde_json::{Value, json};
use tokio::sync::Notify;

use super::fakes::{
    FakeHost, FakeLauncher, PLUGIN_ID, Run, SLUG, Script, alice, grant, program, spec,
};
use crate::plugins::grant::{Grant, Tier};
use crate::plugins::{InvokeError, PluginState, Plugins, StartError, ui};

type Seen = Arc<Mutex<Vec<Invoke>>>;

/// Answers every lifecycle invoke as told, and keeps them.
fn answering(start: Result<Value, ExportError>) -> (Answers, Seen) {
    let seen: Seen = Arc::default();
    let kept = Arc::clone(&seen);
    let answers: Answers = Arc::new(move |invoke: &Invoke| {
        kept.lock().unwrap().push(invoke.clone());
        match invoke.export.as_str() {
            LIFECYCLE_START => Some(start.clone()),
            LIFECYCLE_STOP => Some(Ok(Value::Null)),
            _ => None,
        }
    });
    (answers, seen)
}

fn plugins() -> (
    Plugins,
    Arc<FakeHost>,
    Arc<FakeLauncher>,
    tokio::sync::mpsc::UnboundedReceiver<super::fakes::Started>,
) {
    let host = FakeHost::new(64);
    let (launcher, started) = FakeLauncher::new();
    let plugins = Plugins::with(host.clone(), launcher.clone());
    (plugins, host, launcher, started)
}

#[tokio::test(start_paused = true)]
async fn a_plugin_starts_with_what_it_was_granted() {
    let folder = tempfile::tempdir().unwrap();
    let (plugins, _host, launcher, mut started) = plugins();
    let (answers, seen) = answering(Ok(Value::Null));
    launcher.then(Script::Plugin {
        hello: hello(SLUG),
        answers,
    });
    let granted = grant(
        AttachKind::Account,
        &["network", "accounts.read"],
        &[alice()],
    );
    plugins.start(spec(granted, folder.path())).await.unwrap();
    let program = started.recv().await.unwrap();
    let status = plugins.status(PLUGIN_ID).unwrap();
    assert_eq!(status.state, PluginState::Running { pid: Some(1001) });
    assert!(status.running_since.is_some());
    let start = seen.lock().unwrap()[0].clone();
    assert_eq!(start.export, LIFECYCLE_START);
    let StartArgs { config } = serde_json::from_value(start.args).unwrap();
    let config: StartConfig = serde_json::from_str(&config).unwrap();
    assert_eq!(
        config,
        StartConfig {
            plugin: SLUG.to_owned(),
            version: "1.0.0".to_owned(),
            kind: AttachKind::Account,
            accounts: vec![alice().to_string()],
            permissions: vec!["accounts.read".into(), "network".into(), "storage".into()],
            language: "zh-TW".to_owned(),
        }
    );

    plugins.stop(PLUGIN_ID, PluginGrantEnd::PluginStopped).await;
    assert_eq!(seen.lock().unwrap().last().unwrap().export, LIFECYCLE_STOP);
    assert!(program.exit.is_cancelled());
    assert!(plugins.status(PLUGIN_ID).is_none());
}

#[tokio::test(start_paused = true)]
async fn a_failed_start_is_tried_again_after_a_pause() {
    let folder = tempfile::tempdir().unwrap();
    let (plugins, _host, launcher, mut started) = plugins();
    let (answers, _) = answering(Err(ExportError::new(ExportErrorCode::Failed, "no key")));
    launcher.then(Script::Plugin {
        hello: hello(SLUG),
        answers,
    });
    let error = plugins
        .start(spec(grant(AttachKind::App, &[], &[]), folder.path()))
        .await
        .unwrap_err();
    assert!(
        matches!(&error, StartError::Failed(reason) if reason.contains("no key")),
        "{error}"
    );
    let status = plugins.status(PLUGIN_ID).unwrap();
    assert!(
        matches!(status.state, PluginState::Waiting { .. }),
        "{status:?}"
    );
    assert_eq!(status.failures, 1);
    let mut watch = plugins.watch(PLUGIN_ID).unwrap();
    watch
        .wait_for(|status| matches!(status.state, PluginState::Running { .. }))
        .await
        .unwrap();
    assert_eq!(started.recv().await.unwrap().attempt, 1);
    assert_eq!(started.recv().await.unwrap().attempt, 2);
}

#[tokio::test(start_paused = true)]
async fn ten_failures_in_a_row_leave_it_failed() {
    let folder = tempfile::tempdir().unwrap();
    let (plugins, _host, launcher, _started) = plugins();
    for _ in 0..10 {
        launcher.then(Script::Missing);
    }
    let began = tokio::time::Instant::now();
    assert!(
        plugins
            .start(spec(grant(AttachKind::App, &[], &[]), folder.path()))
            .await
            .is_err()
    );
    let mut watch = plugins.watch(PLUGIN_ID).unwrap();
    let failed = watch
        .wait_for(|status| matches!(status.state, PluginState::Failed { .. }))
        .await
        .unwrap()
        .clone();
    assert_eq!(failed.failures, 10);
    assert_eq!(launcher.launches(), 10);
    // 1 + 2 + 4 + … + 256 seconds of pauses.
    assert_eq!(began.elapsed().as_secs(), 511);
}

#[tokio::test(start_paused = true)]
async fn a_program_the_store_did_not_sign_is_not_tried_again() {
    let folder = tempfile::tempdir().unwrap();
    let (plugins, _host, launcher, _started) = plugins();
    launcher.then(Script::Altered);
    let error = plugins
        .start(spec(grant(AttachKind::App, &[], &[]), folder.path()))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("signed"), "{error}");
    let state = plugins.status(PLUGIN_ID).unwrap().state;
    assert!(matches!(state, PluginState::Failed { .. }), "{state:?}");
    tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
    assert_eq!(launcher.launches(), 1);
    assert_eq!(plugins.log(PLUGIN_ID, 10).len(), 1, "one line says why");
}

#[tokio::test(start_paused = true)]
async fn running_ten_minutes_forgets_the_failures_before() {
    let mut run = Run::start(grant(AttachKind::App, &[], &[])).await;
    run.exit.cancel();
    let second = run.started.recv().await.unwrap();
    assert_eq!(run.plugins.status(PLUGIN_ID).unwrap().failures, 1);
    let mut watch = run.plugins.watch(PLUGIN_ID).unwrap();
    watch
        .wait_for(|status| matches!(status.state, PluginState::Running { .. }))
        .await
        .unwrap();
    tokio::time::advance(Duration::from_secs(11 * 60)).await;
    second.exit.cancel();
    let waiting = watch
        .wait_for(|status| matches!(status.state, PluginState::Waiting { .. }))
        .await
        .unwrap()
        .clone();
    assert_eq!(waiting.failures, 1);
}

#[tokio::test(start_paused = true)]
async fn a_hello_that_does_not_match_or_never_comes_fails() {
    let folder = tempfile::tempdir().unwrap();
    let (plugins, _host, launcher, _started) = plugins();
    let mut other = hello(SLUG);
    other.version = "9.9.9".to_owned();
    launcher.then(Script::Plugin {
        hello: other,
        answers: cm_plugin_channel::testing::lifecycle_answers(),
    });
    let error = plugins
        .start(spec(grant(AttachKind::App, &[], &[]), folder.path()))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("9.9.9"), "{error}");
    plugins.stop(PLUGIN_ID, PluginGrantEnd::PluginStopped).await;

    launcher.then(Script::Silent);
    let began = tokio::time::Instant::now();
    let error = plugins
        .start(spec(grant(AttachKind::App, &[], &[]), folder.path()))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("hello"), "{error}");
    assert_eq!(began.elapsed().as_secs(), 10);
}

#[tokio::test(start_paused = true)]
async fn native_programs_and_reserved_permissions_need_the_top_tier() {
    let folder = tempfile::tempdir().unwrap();
    let (plugins, _host, _launcher, _started) = plugins();
    let mut native = spec(grant(AttachKind::App, &[], &[]), folder.path());
    native.program = program(folder.path());
    assert_eq!(
        plugins.start(native).await,
        Err(StartError::NativeNotAllowed)
    );
    let reserved = Grant::new(
        AttachKind::App,
        Tier::Official,
        &["backend.token".to_owned()],
        &[],
        Vec::new(),
    )
    .unwrap();
    assert_eq!(
        plugins.start(spec(reserved, folder.path())).await,
        Err(StartError::Reserved("backend.token".to_owned()))
    );
}

#[tokio::test(start_paused = true)]
async fn exports_are_invoked_and_waited_for_in_time() {
    let run = Run::start(grant(AttachKind::Account, &[], &[alice()])).await;
    let plugin = Arc::clone(&run.plugin);
    let answering = tokio::spawn(async move {
        let invoke = plugin.next_invoke().await.unwrap();
        assert_eq!(
            (invoke.export.as_str(), invoke.args.clone()),
            (TOOLS_LIST, json!({}))
        );
        plugin.reply(invoke.id, Ok(json!([{ "name": "x" }])));
    });
    let tools = run
        .plugins
        .invoke(PLUGIN_ID, TOOLS_LIST, json!({}))
        .await
        .unwrap();
    assert_eq!(tools, json!([{ "name": "x" }]));
    answering.await.unwrap();
    // Nobody answers this one.
    let began = tokio::time::Instant::now();
    let late = run.plugins.invoke(PLUGIN_ID, TOOLS_LIST, json!({})).await;
    assert!(matches!(late, Err(InvokeError::Timeout)));
    assert_eq!(began.elapsed().as_secs(), 30);
    assert!(matches!(
        run.plugins.invoke("another", TOOLS_LIST, json!({})).await,
        Err(InvokeError::NotRunning)
    ));
}

#[tokio::test(start_paused = true)]
async fn pages_reach_their_plugin() {
    let run = Run::start(grant(AttachKind::App, &["ui"], &[])).await;
    let call = |plugin: &str, page: &str, json: &str| PluginUiCall {
        plugin: plugin.to_owned(),
        page: page.to_owned(),
        json: json.to_owned(),
    };
    ui::call(&run.plugins, call(PLUGIN_ID, "panel", "{\"tap\":1}"))
        .await
        .unwrap();
    let refused = [
        (call(PLUGIN_ID, "other", "{}"), DaemonCode::InvalidRequest),
        (call(PLUGIN_ID, "panel", "{"), DaemonCode::InvalidRequest),
        (call("another", "panel", "{}"), DaemonCode::Unavailable),
    ];
    for (call, expected) in refused {
        assert_eq!(
            ui::call(&run.plugins, call).await.unwrap_err().code,
            expected
        );
    }
}

#[tokio::test(start_paused = true)]
async fn starting_again_replaces_the_program_that_ran() {
    let mut run = Run::start(grant(AttachKind::App, &[], &[])).await;
    let regranted = spec(
        grant(AttachKind::App, &["accounts.read"], &[]),
        run.folder.path(),
    );
    run.plugins.start(regranted).await.unwrap();
    assert!(run.exit.is_cancelled());
    let second = run.started.recv().await.unwrap();
    assert_eq!(second.attempt, 2);
    second
        .plugin
        .call("accounts.list", Value::Null)
        .await
        .unwrap();
    run.plugins.stop_all().await;
    assert!(second.exit.is_cancelled());
    assert!(run.plugins.list().is_empty());
}

/// A reload in developer mode starts the plugin again in place of the run before
/// (`Installer::switch`, `Plugins::start`), as an update does: what that run opened ends with
/// it, and a call of that run still under way opens nothing more (`Caller::ended`).
#[tokio::test(start_paused = true)]
async fn the_conversations_a_plugin_opened_end_when_it_is_reloaded() {
    let mut run = Run::start(grant(AttachKind::App, &["accounts.read"], &[])).await;
    run.plugin.call("accounts.list", Value::Null).await.unwrap();
    let first = run.host.runs.lock().unwrap()[0].clone();
    assert!(!first.is_cancelled(), "its run goes on");
    assert!(run.host.ended.lock().unwrap().is_empty());

    let reloaded = spec(
        grant(AttachKind::App, &["accounts.read"], &[]),
        run.folder.path(),
    );
    run.plugins.start(reloaded).await.unwrap();
    let second = run.started.recv().await.unwrap();
    assert_eq!(*run.host.ended.lock().unwrap(), [PLUGIN_ID.to_owned()]);
    assert!(first.is_cancelled(), "the run before ended");
    second
        .plugin
        .call("accounts.list", Value::Null)
        .await
        .unwrap();
    let now = run.host.runs.lock().unwrap().last().cloned().unwrap();
    assert!(!now.is_cancelled(), "the new run's calls go on");
}

/// Turning a plugin off, removing it and signing its member out all stop it (`Plugins::stop`,
/// as `install::members` does on signing out): none of the conversations it opened goes on.
#[tokio::test(start_paused = true)]
async fn the_conversations_a_plugin_opened_end_when_it_stops() {
    let folder = tempfile::tempdir().unwrap();
    let (plugins, host, launcher, mut started) = plugins();
    let (answers, _seen) = answering(Ok(Value::Null));
    launcher.then(Script::Plugin {
        hello: hello(SLUG),
        answers,
    });
    let granted = grant(AttachKind::Account, &["chat.send"], &[alice()]);
    plugins.start(spec(granted, folder.path())).await.unwrap();
    let _program = started.recv().await.unwrap();
    assert!(
        host.ended.lock().unwrap().is_empty(),
        "nothing ends while it runs"
    );

    plugins.stop(PLUGIN_ID, PluginGrantEnd::PluginStopped).await;
    assert_eq!(*host.ended.lock().unwrap(), [PLUGIN_ID.to_owned()]);
}

/// The app tells by its state whether a conversation it opened still has a plugin to go on for:
/// one that failed no longer counts as running while they end, which takes seconds.
#[tokio::test(start_paused = true)]
async fn a_plugin_that_failed_does_not_run_while_its_conversations_end() {
    let mut run = Run::start(grant(AttachKind::App, &[], &[])).await;
    let ending = Arc::new(Notify::new());
    *run.host.ending.lock().unwrap() = Some(Arc::clone(&ending));
    let mut watch = run.plugins.watch(PLUGIN_ID).unwrap();
    run.exit.cancel();
    let waiting = watch.wait_for(|status| matches!(status.state, PluginState::Waiting { .. }));
    tokio::time::timeout(Duration::from_secs(60), waiting)
        .await
        .expect("it says so before they have ended")
        .unwrap();
    assert!(run.host.ended.lock().unwrap().is_empty());

    // It starts again only after them.
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert!(run.started.try_recv().is_err());
    ending.notify_one();
    assert_eq!(run.started.recv().await.unwrap().attempt, 2);
    assert_eq!(*run.host.ended.lock().unwrap(), [PLUGIN_ID.to_owned()]);
}
