//! Granted sessions as a plugin asks for them, through a real channel and gate, and how they
//! end with what becomes of the plugin.

use std::sync::Arc;

use cm_plugin_channel::exports::AttachKind;
use cm_plugin_channel::official::{SESSIONS_CHANGED, SESSIONS_END, SESSIONS_REQUEST};
use cm_plugin_channel::testing::{Subscription, hello, lifecycle_answers};
use cm_plugin_channel::{ErrorCode, PluginKind};
use cm_proto::PluginGrantEnd;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::fakes::{PLUGIN_ID, Run, SLUG, Script, program, spec};
use super::official::{native, next, official};
use crate::plugins::PluginSpec;
use crate::plugins::grants::testing::Desk;

/// An official plugin that may ask for sessions, where the person allows every one of them.
async fn host() -> (Run, Arc<Desk>) {
    let run = native(official(AttachKind::App, &["sessions.host"])).await;
    let desk = Desk::of(&run.plugins.official.grants);
    (run, desk)
}

async fn ask(run: &Run) -> Value {
    run.plugin
        .call(SESSIONS_REQUEST, json!({ "peerLabel": "Chen" }))
        .await
        .unwrap()
}

/// Asks for a session, which the person allows; its id.
async fn allowed(run: &Run) -> String {
    let grant = ask(run).await["grant"].as_str().unwrap().to_owned();
    run.plugins.official.grants.answer(&grant, true).unwrap();
    grant
}

async fn change(changes: &mut Subscription) -> Value {
    serde_json::from_str(&next(changes).await.1).unwrap()
}

/// How the only session ended, once its record says so.
async fn reason(desk: &Desk) -> String {
    for _ in 0..100 {
        if let Some((_, reason)) = desk.row().ended {
            return reason;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("it goes on: {:?}", desk.row());
}

#[tokio::test(start_paused = true)]
async fn a_plugin_asks_hears_what_becomes_of_it_and_ends_it() {
    let (run, desk) = host().await;
    let mut changes = run.plugin.subscribe(&[SESSIONS_CHANGED]).await.unwrap();
    let asked = run
        .plugin
        .call(
            SESSIONS_REQUEST,
            json!({ "peerLabel": "Chen", "peerDetail": "Chen's computer" }),
        )
        .await
        .unwrap();
    let grant = asked["grant"].as_str().unwrap();
    assert_eq!(asked["protocol"], cm_proto::PROTOCOL_VERSION);
    let asking = change(&mut changes).await;
    assert_eq!(
        asking,
        json!({ "grant": grant, "state": "asking", "until": asked["until"] })
    );
    let shown = desk.last().grants[0].clone();
    assert_eq!(
        (shown.plugin.as_str(), shown.peer_detail.as_deref()),
        (PLUGIN_ID, Some("Chen's computer"))
    );

    run.plugins.official.grants.answer(grant, true).unwrap();
    let waiting = change(&mut changes).await;
    assert_eq!(waiting["state"], "waiting");
    assert!(waiting["endpoint"].is_string());

    let end = || run.plugin.call(SESSIONS_END, json!({ "grant": grant }));
    assert_eq!(end().await.unwrap(), Value::Null);
    let ended = change(&mut changes).await;
    assert_eq!(
        ended,
        json!({ "grant": grant, "state": "ended", "reason": "byPlugin" })
    );
    assert_eq!(end().await.unwrap(), Value::Null, "as often as it likes");

    for params in [json!({}), json!({ "peerLabel": "" }), Value::Null] {
        let error = run.plugin.call(SESSIONS_REQUEST, params).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::Invalid);
    }
}

#[tokio::test(start_paused = true)]
async fn a_session_ends_when_its_plugin_is_stopped_for_the_reason_given() {
    for (why, reason_given) in [
        (PluginGrantEnd::PluginDisabled, "pluginDisabled"),
        (PluginGrantEnd::PluginRemoved, "pluginRemoved"),
        (PluginGrantEnd::PluginBlocked, "pluginBlocked"),
        (PluginGrantEnd::SignedOut, "signedOut"),
    ] {
        let (run, desk) = host().await;
        allowed(&run).await;
        run.plugins.stop(PLUGIN_ID, why).await;
        assert_eq!(reason(&desk).await, reason_given);
    }
}

#[tokio::test(start_paused = true)]
async fn a_session_ends_when_its_plugin_crashes() {
    let (mut run, desk) = host().await;
    let grant = allowed(&run).await;
    let mut hello = hello(SLUG);
    hello.kind = PluginKind::Native;
    let answers = lifecycle_answers();
    run.launcher.then(Script::Plugin { hello, answers });
    run.exit.cancel();
    assert_eq!(reason(&desk).await, "pluginStopped");
    // It starts again, and hears how the session it had ended.
    let again = run.started.recv().await.unwrap();
    let mut changes = again.plugin.subscribe(&[SESSIONS_CHANGED]).await.unwrap();
    assert_eq!(
        change(&mut changes).await,
        json!({ "grant": grant, "state": "ended", "reason": "pluginStopped" })
    );
}

#[tokio::test(start_paused = true)]
async fn a_session_ends_when_another_version_takes_the_plugins_place() {
    for (version, reason_given) in [("1.1.0", "pluginUpdated"), ("1.0.0", "pluginStopped")] {
        let (run, desk) = host().await;
        allowed(&run).await;
        let granted = official(AttachKind::App, &["sessions.host"]);
        let next = PluginSpec {
            version: version.to_owned(),
            program: program(run.folder.path()),
            ..spec(granted, run.folder.path())
        };
        let _ = run.plugins.start(next).await;
        assert_eq!(reason(&desk).await, reason_given);
    }
}

#[tokio::test(start_paused = true)]
async fn a_stopping_daemon_ends_the_session_and_starts_no_other() {
    let (run, desk) = host().await;
    allowed(&run).await;
    run.plugins.stop_all().await;
    let (_, reason) = desk.row().ended.expect("written before it stops");
    assert_eq!(reason, "daemonStopped");
}
