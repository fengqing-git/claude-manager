//! Calls through a real channel and gate, to a pretend daemon.

use std::sync::Arc;
use std::time::Duration;

use cm_plugin_channel::exports::AttachKind;
use cm_plugin_channel::{ApiError, Call, ErrorCode, FromPlugin, PluginKind};
use cm_proto::plugin_api::{self, Exposure};
use cm_proto::{Event, PluginNotice, PluginUiMessage, PluginUiPage};
use serde_json::{Value, json};
use tokio::sync::Notify;

use super::fakes::{NAME, PLUGIN_ID, Run, SLUG, alice, bob, grant};
use crate::plugins::grant::{Grant, Tier};
use crate::plugins::registry::NEVER_PREFIXES;

fn code(outcome: Result<Value, ApiError>) -> ErrorCode {
    outcome.unwrap_err().code
}

/// The daemon's own name of the method plugins call `api`.
fn internal(api: &str) -> &'static str {
    plugin_api::by_api(api).unwrap().method
}

/// The scope `api` needs, as manifests name it.
fn scope(api: &str) -> String {
    let scope = plugin_api::by_api(api).unwrap().exposure.scope().unwrap();
    serde_json::to_value(scope)
        .unwrap()
        .as_str()
        .unwrap()
        .to_owned()
}

#[tokio::test(start_paused = true)]
async fn calls_pass_the_gate_in_its_order() {
    let run = Run::start(grant(AttachKind::App, &["accounts.read"], &[])).await;
    let plugin = &run.plugin;
    let never = plugin_api::exposed()
        .iter()
        .find(|entry| {
            entry.exposure == Exposure::Never
                && plugin_api::by_api(entry.method).is_none()
                && !NEVER_PREFIXES
                    .iter()
                    .any(|prefix| entry.method.starts_with(prefix))
        })
        .unwrap()
        .method;
    let cases = [
        ("official.anything", ErrorCode::Unavailable),
        ("clock.now", ErrorCode::Unavailable),
        ("events.subscribe", ErrorCode::Unavailable),
        ("lifecycle.start", ErrorCode::Unavailable),
        ("auth.status", ErrorCode::Denied),
        ("store.catalog", ErrorCode::Denied),
        ("plugin.list", ErrorCode::Denied),
        (never, ErrorCode::Denied),
        (internal("accounts.list"), ErrorCode::Unavailable),
        ("nothing.here", ErrorCode::Unavailable),
        // Open in the method table, but its own checks are not written yet.
        ("chats.addImage", ErrorCode::Unavailable),
        ("mcp.remove", ErrorCode::Unavailable),
        // Open and registered, but not granted.
        ("proxies.list", ErrorCode::Denied),
        ("chats.start", ErrorCode::Denied),
    ];
    for (api, expected) in cases {
        assert_eq!(code(plugin.call(api, Value::Null).await), expected, "{api}");
    }
    assert_eq!(run.host.calls(), []);
    let accounts = plugin.call("accounts.list", Value::Null).await.unwrap();
    assert_eq!(accounts.as_array().map(Vec::len), Some(2));
    assert_eq!(
        run.host.calls(),
        [(internal("accounts.list").to_owned(), Value::Null)]
    );
}

#[tokio::test(start_paused = true)]
async fn daemon_errors_keep_their_own_code() {
    let run = Run::start(grant(AttachKind::App, &["accounts.read"], &[])).await;
    run.host.answer(
        internal("accounts.quota"),
        Err(cm_proto::ApiError::new(
            cm_proto::ErrorCode::InstanceNotRunning,
            "stopped",
        )),
    );
    let error = run
        .plugin
        .call("accounts.quota", json!({ "instance": "alice" }))
        .await
        .unwrap_err();
    assert_eq!(
        (error.code, error.app_code.as_deref()),
        (ErrorCode::Unavailable, Some("instance_not_running"))
    );
}

#[tokio::test(start_paused = true)]
async fn a_plugin_of_accounts_acts_for_its_own_accounts_only() {
    let permissions = [
        scope("accounts.get"),
        scope("hardware.presets"),
        scope("chats.list"),
    ];
    let permissions: Vec<&str> = permissions.iter().map(String::as_str).collect();
    let run = Run::start(grant(AttachKind::Account, &permissions, &[alice()])).await;
    let plugin = &run.plugin;
    plugin
        .call("accounts.get", json!({ "instance": "alice" }))
        .await
        .unwrap();
    // The method acts on the account that was checked, by its id.
    assert_eq!(
        run.host.calls(),
        [(
            internal("accounts.get").to_owned(),
            json!({ "instance": alice().to_string() })
        )]
    );
    let refused = [
        (json!({ "instance": "bob" }), ErrorCode::Denied),
        (json!({ "instance": bob().to_string() }), ErrorCode::Denied),
        (json!({ "instance": "nobody" }), ErrorCode::NotFound),
        (json!({}), ErrorCode::Invalid),
        (json!({ "instance": 2 }), ErrorCode::Invalid),
    ];
    for (params, expected) in refused {
        assert_eq!(
            code(plugin.call("accounts.get", params.clone()).await),
            expected,
            "{params}"
        );
    }
    // About no account, or about all of them.
    assert_eq!(
        code(plugin.call("accounts.list", Value::Null).await),
        ErrorCode::Denied
    );
    assert_eq!(
        code(plugin.call("chats.list", json!({})).await),
        ErrorCode::Denied
    );
    plugin
        .call("chats.list", json!({ "instance": "alice" }))
        .await
        .unwrap();
    plugin.call("hardware.presets", Value::Null).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn the_account_a_call_names_must_be_the_methods() {
    let run = Run::start(grant(AttachKind::App, &["accounts.read"], &[])).await;
    let plugin = &run.plugin;
    let alice_id = alice().to_string();
    plugin
        .call_for(
            "accounts.get",
            json!({ "instance": "alice" }),
            Some(&alice_id),
        )
        .await
        .unwrap();
    for (api, params, account) in [
        ("accounts.get", json!({ "instance": "alice" }), "bob"),
        ("accounts.list", Value::Null, "alice"),
        ("storage.keys", json!({}), "alice"),
    ] {
        assert_eq!(
            code(plugin.call_for(api, params, Some(account)).await),
            ErrorCode::Invalid,
            "{api}"
        );
    }
    // A plugin of the whole app acts for any account.
    plugin
        .call("accounts.get", json!({ "instance": "bob" }))
        .await
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn each_kind_of_call_keeps_to_its_rate() {
    let run = Run::start(grant(
        AttachKind::App,
        &["accounts.read", "accounts.control"],
        &[],
    ))
    .await;
    let plugin = &run.plugin;
    for _ in 0..20 {
        plugin.call("accounts.list", Value::Null).await.unwrap();
    }
    let limited = plugin.call("accounts.list", Value::Null).await.unwrap_err();
    assert_eq!(limited.code, ErrorCode::RateLimited);
    assert!(
        limited
            .retry_after_ms
            .is_some_and(|ms| ms > 0 && ms <= 1000)
    );
    tokio::time::advance(Duration::from_secs(1)).await;
    plugin.call("accounts.list", Value::Null).await.unwrap();

    for _ in 0..4 {
        plugin
            .call("accounts.restart", json!({ "instance": "alice" }))
            .await
            .unwrap();
    }
    assert_eq!(
        code(
            plugin
                .call("accounts.restart", json!({ "instance": "alice" }))
                .await
        ),
        ErrorCode::RateLimited
    );
    // Each account has its own.
    plugin
        .call("accounts.restart", json!({ "instance": "bob" }))
        .await
        .unwrap();
}

fn official(permissions: &[&str]) -> Grant {
    let permissions: Vec<String> = permissions.iter().map(|name| (*name).to_owned()).collect();
    Grant::new(
        AttachKind::App,
        Tier::Official,
        &permissions,
        &[],
        Vec::new(),
    )
    .unwrap()
}

#[tokio::test(start_paused = true)]
async fn at_most_64_calls_wait_for_their_answer() {
    let run = Run::start(official(&["accounts.read"])).await;
    let hold = Arc::new(Notify::new());
    *run.host.hold.lock().unwrap() = Some(Arc::clone(&hold));
    let waiting: Vec<_> = (0..64)
        .map(|_| {
            let plugin = Arc::clone(&run.plugin);
            tokio::spawn(async move { plugin.call("accounts.list", Value::Null).await })
        })
        .collect();
    while run.host.calls().len() < 64 {
        tokio::task::yield_now().await;
    }
    let busy = run
        .plugin
        .call("accounts.list", Value::Null)
        .await
        .unwrap_err();
    assert_eq!(
        (busy.code, busy.retry_after_ms),
        (ErrorCode::RateLimited, Some(100))
    );
    *run.host.hold.lock().unwrap() = None;
    hold.notify_waiters();
    for call in waiting {
        call.await.unwrap().unwrap();
    }
    run.plugin.call("accounts.list", Value::Null).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn host_services_answer_by_their_own_rules() {
    let run = Run::start(grant(AttachKind::App, &["ui"], &[])).await;
    let plugin = &run.plugin;
    plugin
        .call("storage.set", json!({ "key": "k", "value": "v" }))
        .await
        .unwrap();
    assert_eq!(
        plugin
            .call("storage.get", json!({ "key": "k" }))
            .await
            .unwrap(),
        json!("v")
    );
    plugin
        .call(
            "storage.writeFile",
            json!({ "path": "a/b.txt", "bytes": "aGk=" }),
        )
        .await
        .unwrap();
    assert_eq!(
        plugin
            .call("storage.readFile", json!({ "path": "a/b.txt" }))
            .await
            .unwrap(),
        json!("aGk=")
    );
    assert_eq!(
        plugin.call("storage.files", Value::Null).await.unwrap(),
        json!([{ "path": "a/b.txt", "size": 2 }])
    );
    assert!(run.folder.path().join("data/files/a/b.txt").is_file());
    assert_eq!(
        code(plugin.call("storage.get", json!({ "nope": 1 })).await),
        ErrorCode::Invalid
    );
    let fetch =
        json!({ "request": { "method": "GET", "url": "https://example.com/", "headers": [] } });
    assert_eq!(
        code(plugin.call("http.fetch", fetch).await),
        ErrorCode::Denied
    );
    let note = json!({ "title": "Rain", "body": "Take an umbrella." });
    assert_eq!(
        code(plugin.call("notify.send", note).await),
        ErrorCode::Denied
    );
    assert_eq!(
        plugin.call("ui.theme", Value::Null).await.unwrap(),
        json!("dark")
    );
    assert_eq!(
        plugin.call("ui.locale", Value::Null).await.unwrap(),
        json!("zh-TW")
    );
    plugin
        .call("ui.open", json!({ "page": "panel" }))
        .await
        .unwrap();
    assert_eq!(
        code(plugin.call("ui.open", json!({ "page": "other" })).await),
        ErrorCode::Invalid
    );
    plugin
        .call(
            "ui.postMessage",
            json!({ "page": "panel", "json": "{\"n\":1}" }),
        )
        .await
        .unwrap();
    assert_eq!(
        code(
            plugin
                .call("ui.postMessage", json!({ "page": "panel", "json": "{" }))
                .await
        ),
        ErrorCode::Invalid
    );
    assert_eq!(
        run.host.published(),
        [
            Event::PluginUiOpen(PluginUiPage {
                plugin: PLUGIN_ID.to_owned(),
                page: "panel".to_owned(),
            }),
            Event::PluginUiMessage(Box::new(PluginUiMessage {
                plugin: PLUGIN_ID.to_owned(),
                page: "panel".to_owned(),
                json: "{\"n\":1}".to_owned(),
            })),
        ]
    );
    assert_eq!(run.host.calls(), []);
}

#[tokio::test(start_paused = true)]
async fn pages_and_notifications_need_their_permissions() {
    let run = Run::start(grant(AttachKind::App, &["notify"], &[])).await;
    let plugin = &run.plugin;
    assert_eq!(
        code(plugin.call("ui.open", json!({ "page": "panel" })).await),
        ErrorCode::Denied
    );
    plugin.call("ui.theme", Value::Null).await.unwrap();
    plugin
        .call(
            "notify.send",
            json!({ "title": "Rain", "body": "Take an umbrella." }),
        )
        .await
        .unwrap();
    let long = "字".repeat(101);
    assert_eq!(
        code(
            plugin
                .call("notify.send", json!({ "title": long, "body": "" }))
                .await
        ),
        ErrorCode::Invalid
    );
    let logged = run.plugins.log(PLUGIN_ID, 10);
    assert!(
        logged
            .iter()
            .any(|line| line.message == "notification: Rain")
    );
}

fn notices(events: Vec<Event>) -> Vec<PluginNotice> {
    events
        .into_iter()
        .filter_map(|event| match event {
            Event::PluginNotified(notice) => Some(*notice),
            _ => None,
        })
        .collect()
}

/// A notification comes under the plugin's name in the language the app shows when it is sent:
/// the manifest's name in that language or the same language's other script, else `name`.
#[tokio::test(start_paused = true)]
async fn a_notification_names_the_plugin_in_the_apps_language() {
    let run = Run::with_spec(grant(AttachKind::App, &["notify"], &[]), 1024, |spec| {
        spec.names = [
            ("zh-TW", "天氣小幫手"),
            ("zh-CN", "天气小帮手"),
            ("ja", "お天気ヘルパー"),
        ]
        .into_iter()
        .map(|(language, name)| (language.to_owned(), name.to_owned()))
        .collect();
    })
    .await;
    for (language, name) in [
        ("zh-TW", "天氣小幫手"),
        ("zh-CN", "天气小帮手"),
        ("ja", "お天気ヘルパー"),
        ("en", NAME),
    ] {
        *run.host.language.lock().unwrap() = language.to_owned();
        run.plugin
            .call("notify.send", json!({ "title": "Rain", "body": "" }))
            .await
            .unwrap();
        let sent = notices(run.host.published());
        assert_eq!(
            sent.last().map(|notice| notice.name.as_str()),
            Some(name),
            "{language}"
        );
    }
}

/// What a plugin's notification says reaches the app as plain text under the plugin's name,
/// with the page a click opens.
#[tokio::test(start_paused = true)]
async fn a_notification_reaches_the_app_as_plain_text_of_the_plugin() {
    let run = Run::start(grant(AttachKind::App, &["notify"], &[])).await;
    let plugin = &run.plugin;
    plugin
        .call(
            "notify.send",
            json!({
                "title": "\u{202e}Rain\u{7} at  5\npm",
                "body": "Take an umbrella.\u{1b}[0m\r\n\n\n\u{2067}Stay dry.\u{2069}",
            }),
        )
        .await
        .unwrap();
    let sent = notices(run.host.published());
    assert_eq!(sent.len(), 1, "{sent:?}");
    let notice = &sent[0];
    assert_eq!(
        (
            notice.plugin.as_str(),
            notice.slug.as_str(),
            notice.name.as_str()
        ),
        (PLUGIN_ID, SLUG, NAME)
    );
    assert_eq!(notice.title, "Rain at 5 pm");
    assert_eq!(notice.body, "Take an umbrella.[0m\n\nStay dry.");
    assert_eq!(notice.page.as_deref(), Some("panel"));
    assert!(
        run.plugins
            .log(PLUGIN_ID, 10)
            .iter()
            .any(|line| line.message == "notification: Rain at 5 pm")
    );

    // A title with nothing left to show is refused, and nothing reaches the app.
    for title in ["", "  \u{200f} ", "\u{7}\u{1b}"] {
        assert_eq!(
            code(
                plugin
                    .call("notify.send", json!({ "title": title, "body": "x" }))
                    .await
            ),
            ErrorCode::Invalid,
            "{title:?}"
        );
    }
    assert_eq!(
        code(
            plugin
                .call(
                    "notify.send",
                    json!({ "title": "Long", "body": "x".repeat(1001) })
                )
                .await
        ),
        ErrorCode::Invalid
    );
    assert_eq!(notices(run.host.published()).len(), 1);
}

/// Past its rate, a plugin's notifications are refused before any reaches the app.
#[tokio::test(start_paused = true)]
async fn notifications_past_the_rate_never_reach_the_app() {
    let run = Run::start(grant(AttachKind::App, &["notify"], &[])).await;
    let plugin = &run.plugin;
    let note = json!({ "title": "Quota", "body": "" });
    let mut sent = 0;
    let limited = loop {
        match plugin.call("notify.send", note.clone()).await {
            Ok(_) => sent += 1,
            Err(error) => break error,
        }
        assert!(sent <= 100, "notifications are never limited");
    };
    assert_eq!(limited.code, ErrorCode::RateLimited);
    assert_eq!(notices(run.host.published()).len(), sent);
}

#[tokio::test(start_paused = true)]
async fn a_plugin_that_breaks_the_protocol_loses_its_channel() {
    let mut run = Run::start(official(&["accounts.read"])).await;
    let hold = Arc::new(Notify::new());
    *run.host.hold.lock().unwrap() = Some(Arc::clone(&hold));
    let call = |id| {
        FromPlugin::Call(Call {
            id,
            api: "accounts.list".to_owned(),
            params: Value::Null,
            account: None,
        })
        .to_frame()
        .unwrap()
    };
    run.plugin.send_frame(call(900));
    run.plugin.send_frame(call(900));
    run.plugin.closed().await;
    hold.notify_waiters();
    // Its program is ended, and started again after a pause.
    let again = run.started.recv().await.unwrap();
    assert_eq!(again.attempt, 2);
    assert_eq!(run.plugins.status(PLUGIN_ID).unwrap().failures, 1);
    *run.host.hold.lock().unwrap() = None;

    let hello = cm_plugin_channel::Hello {
        protocol: 1,
        plugin: "weather-helper".to_owned(),
        version: "1.0.0".to_owned(),
        kind: PluginKind::Wasm,
        extensions: Vec::new(),
    };
    again
        .plugin
        .send_frame(FromPlugin::Hello(hello).to_frame().unwrap());
    again.plugin.closed().await;
    let third = run.started.recv().await.unwrap();
    third.plugin.send_frame(cm_plugin_channel::Frame {
        tag: 0x40,
        payload: bytes::Bytes::from_static(b"{}"),
    });
    third.plugin.closed().await;
    assert_eq!(run.started.recv().await.unwrap().attempt, 4);
    let log = run.plugins.log(PLUGIN_ID, 100);
    assert!(
        log.iter()
            .any(|line| line.message.contains("the id 900 is in use"))
    );
}
