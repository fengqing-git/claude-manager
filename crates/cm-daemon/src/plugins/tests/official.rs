//! What only official plugins with a program of their own get, through a real channel and gate.

use cm_plugin_channel::exports::AttachKind;
use cm_plugin_channel::official::{BACKEND_TOKEN, SESSIONS_CHANGED};
use cm_plugin_channel::testing::{Delivery, Subscription, hello, lifecycle_answers};
use cm_plugin_channel::{ApiError, EndReason, ErrorCode, PluginKind, RESERVED_PERMISSIONS};
use cm_proto::{Event, Removed};
use serde_json::{Value, json};

use super::fakes::{
    FakeHost, FakeLauncher, PLUGIN_ID, Run, SLUG, Script, alice, grant, program, spec,
};
use crate::plugins::gate::Gate;
use crate::plugins::grant::{Grant, Tier};
use crate::plugins::news::Keep;
use crate::plugins::official::{CALLS, EVENTS};
use crate::plugins::{PluginSpec, Plugins};

pub(super) fn official(kind: AttachKind, permissions: &[&str]) -> Grant {
    let permissions: Vec<String> = permissions.iter().map(|name| (*name).to_owned()).collect();
    let accounts = match kind {
        AttachKind::App => Vec::new(),
        AttachKind::Account => vec![alice()],
    };
    Grant::new(kind, Tier::Official, &permissions, &[], accounts).unwrap()
}

/// A plugin that is a program of its own, started with `grant`.
pub(super) async fn native(grant: Grant) -> Run {
    native_with(grant, |_| {}).await
}

pub(super) async fn native_with(grant: Grant, edit: impl FnOnce(&mut PluginSpec)) -> Run {
    let folder = tempfile::tempdir().unwrap();
    let host = FakeHost::new(1024);
    let (launcher, mut started) = FakeLauncher::new();
    let mut hello = hello(SLUG);
    hello.kind = PluginKind::Native;
    launcher.then(Script::Plugin {
        hello,
        answers: lifecycle_answers(),
    });
    let plugins = Plugins::with(host.clone(), launcher.clone());
    let mut spec = spec(grant, folder.path());
    spec.program = program(folder.path());
    edit(&mut spec);
    plugins.start(spec).await.unwrap();
    let first = started.recv().await.unwrap();
    Run {
        plugins,
        host,
        launcher,
        started,
        plugin: first.plugin,
        exit: first.exit,
        folder,
    }
}

pub(super) async fn next(subscription: &mut Subscription) -> (String, String) {
    match subscription.next().await {
        Some(Delivery::Event(message)) => {
            assert_eq!(message.account, None);
            (message.name, message.json)
        }
        other => panic!("expected an event, got {other:?}"),
    }
}

/// What the gate says of every official call and event, for a plugin of `kind` with `grant`.
async fn verdicts(grant: Grant, kind: PluginKind) -> Vec<Option<ErrorCode>> {
    let gate = Gate::new(grant.into(), kind, FakeHost::new(1));
    let mut verdicts = Vec::new();
    for (name, _) in CALLS {
        let call = cm_plugin_channel::Call {
            id: 1,
            api: (*name).to_owned(),
            params: Value::Null,
            account: None,
        };
        let refused = gate.check_call(&call).await.err();
        verdicts.push(refused.map(|error| error.code));
    }
    for (name, _) in EVENTS {
        let names = [(*name).to_owned()];
        let refused = gate.check_subscribe(&names).err();
        verdicts.push(refused.map(|(error, _)| error.code));
    }
    verdicts
}

#[tokio::test]
async fn only_an_official_program_with_the_permission_gets_them() {
    let all = CALLS.len() + EVENTS.len();
    let full = |tier| {
        let permissions: Vec<String> = RESERVED_PERMISSIONS
            .iter()
            .map(|name| (*name).to_owned())
            .collect();
        Grant::new(AttachKind::App, tier, &permissions, &[], Vec::new()).unwrap()
    };
    let granted = verdicts(full(Tier::Official), PluginKind::Native).await;
    assert_eq!(granted, vec![None; all]);
    // For every other plugin they are not there, whatever its grant says.
    let hidden = vec![Some(ErrorCode::Unavailable); all];
    for (tier, kind) in [
        (Tier::Official, PluginKind::Wasm),
        (Tier::Partner, PluginKind::Native),
        (Tier::Partner, PluginKind::Wasm),
        (Tier::Regular, PluginKind::Native),
        (Tier::Regular, PluginKind::Wasm),
    ] {
        assert_eq!(
            verdicts(full(tier), kind).await,
            hidden,
            "{tier:?} {kind:?}"
        );
    }
    // An official program hears which of them it was not granted.
    let denied = vec![Some(ErrorCode::Denied); all];
    let without = official(AttachKind::App, &["notify", "network"]);
    assert_eq!(verdicts(without, PluginKind::Native).await, denied);
    // They are about the whole app, not about some accounts.
    let of_accounts = official(AttachKind::Account, RESERVED_PERMISSIONS);
    assert_eq!(verdicts(of_accounts, PluginKind::Native).await, denied);
}

#[tokio::test(start_paused = true)]
async fn each_permission_opens_its_own_names_alone() {
    for permission in RESERVED_PERMISSIONS {
        let grant = official(AttachKind::App, &[permission]);
        let expected: Vec<_> = CALLS
            .iter()
            .chain(EVENTS)
            .map(|(_, needed)| (needed != permission).then_some(ErrorCode::Denied))
            .collect();
        assert_eq!(
            verdicts(grant, PluginKind::Native).await,
            expected,
            "{permission}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_token_is_asked_for_under_the_plugins_own_name() {
    let run = native(official(AttachKind::App, &["backend.token"])).await;
    let answer = run
        .plugin
        .call(
            BACKEND_TOKEN,
            json!({ "plugin": "another", "slug": "another" }),
        )
        .await
        .unwrap();
    assert_eq!(
        answer,
        json!({
            "token": "cmpt_pretend",
            "expiresAt": "2026-12-15T15:20:00Z",
            "server": "https://server.example",
            "device": "this-computer",
        })
    );
    assert_eq!(*run.host.tokens.lock().unwrap(), [SLUG]);
    let alice = alice().to_string();
    let about_one = run
        .plugin
        .call_for(BACKEND_TOKEN, Value::Null, Some(&alice))
        .await;
    assert_eq!(code(about_one), ErrorCode::Invalid);
    assert_eq!(
        code(run.plugin.call("official.backend.other", Value::Null).await),
        ErrorCode::Unavailable
    );

    let other = Run::start(grant(AttachKind::App, &["accounts.read"], &[])).await;
    assert_eq!(
        code(other.plugin.call(BACKEND_TOKEN, Value::Null).await),
        ErrorCode::Unavailable
    );
    assert_eq!(*other.host.tokens.lock().unwrap(), [""; 0]);
}

fn code(outcome: Result<Value, ApiError>) -> ErrorCode {
    outcome.unwrap_err().code
}

#[tokio::test(start_paused = true)]
async fn its_own_events_come_with_the_daemons_to_it_alone() {
    let run = native(official(
        AttachKind::App,
        &["accounts.read", "sessions.host"],
    ))
    .await;
    let news = &run.plugins.official.news;
    news.tell(PLUGIN_ID, SESSIONS_CHANGED, Keep::NEWEST, &json!(1));
    let mut both = run
        .plugin
        .subscribe(&["accounts.removed", SESSIONS_CHANGED, SESSIONS_CHANGED])
        .await
        .unwrap();
    assert_eq!(
        next(&mut both).await,
        (SESSIONS_CHANGED.to_owned(), "1".to_owned())
    );
    news.tell("another", SESSIONS_CHANGED, Keep::NEWEST, &json!(2));
    news.tell(PLUGIN_ID, SESSIONS_CHANGED, Keep::NEWEST, &json!(3));
    assert_eq!(next(&mut both).await.1, "3");
    run.host
        .emit(Event::InstanceRemoved(Removed { id: alice() }));
    match both.next().await {
        Some(Delivery::Event(message)) => assert_eq!(message.name, "accounts.removed"),
        other => panic!("expected an event, got {other:?}"),
    }
    // One that did not ask for them hears nothing of them.
    let mut accounts = run.plugin.subscribe(&["accounts.removed"]).await.unwrap();
    news.tell(PLUGIN_ID, SESSIONS_CHANGED, Keep::NEWEST, &json!(4));
    assert_eq!(next(&mut both).await.1, "4");
    run.plugin.call("storage.keys", json!({})).await.unwrap();
    assert!(accounts.try_next().is_none());
}

#[tokio::test(start_paused = true)]
async fn one_that_falls_behind_hears_the_newest_once_it_subscribes_again() {
    let run = native(official(AttachKind::App, &["sessions.host"])).await;
    let mut subscription = run.plugin.subscribe(&[SESSIONS_CHANGED]).await.unwrap();
    // The subscription is heard from once the daemon forwards.
    run.plugins
        .official
        .news
        .tell(PLUGIN_ID, SESSIONS_CHANGED, Keep::NEWEST, &json!("first"));
    assert_eq!(next(&mut subscription).await.1, "\"first\"");
    for n in 0..1000 {
        run.plugins
            .official
            .news
            .tell(PLUGIN_ID, SESSIONS_CHANGED, Keep::NEWEST, &json!(n));
    }
    let ended = loop {
        match subscription.next().await {
            Some(Delivery::Event(_)) => {}
            other => break other,
        }
    };
    assert_eq!(ended, Some(Delivery::Ended(Some(EndReason::Lagged))));
    let mut again = run.plugin.subscribe(&[SESSIONS_CHANGED]).await.unwrap();
    assert_eq!(next(&mut again).await.1, "999");
}
