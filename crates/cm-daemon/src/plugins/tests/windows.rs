//! The windows of official plugins, asked for through a real channel and gate.

use cm_platform::ipc::Listener;
use cm_plugin_channel::exports::AttachKind;
use cm_plugin_channel::official::windows::{
    CLOSE_FLOATING, CLOSE_LINKED, FLOATING_CLOSED, NEW_ENDPOINT, OPEN_LINKED,
};
use cm_plugin_channel::testing::{hello, lifecycle_answers};
use cm_plugin_channel::{ErrorCode, PluginKind};
use cm_proto::{
    ClientKind, ClosedFloatingWindow, Event, FloatingCorner, FloatingWindowEnd, PluginUiPage,
    PluginWindows,
};
use serde_json::{Value, json};

use super::fakes::{PLUGIN_ID, Run, SLUG, Script};
use super::official::{native, native_with, next, official};
use crate::plugins::windows::testing::FakeApp;
use crate::plugins::windows::{FloatingPage, floating_gone};

/// A plugin whose page `storm` floats, and its page `panel` does not.
async fn with_floating_page() -> Run {
    let titles = [("en", "Storm"), ("zh-TW", "風暴")];
    let storm = FloatingPage {
        id: "storm".to_owned(),
        titles: titles
            .map(|(language, title)| (language.to_owned(), title.to_owned()))
            .into(),
        width: 380,
        height: 196,
        corner: FloatingCorner::Auto,
    };
    let grant = official(AttachKind::App, &["ui", "ui.floating"]);
    native_with(grant, |spec| {
        spec.pages = vec!["panel".to_owned(), "storm".to_owned()];
        spec.floating = vec![storm];
    })
    .await
}

fn on(page: &str) -> Value {
    json!({ "page": page })
}

#[tokio::test(start_paused = true)]
async fn a_linked_window_is_asked_for_at_an_endpoint_the_plugin_was_given() {
    let run = native(official(AttachKind::App, &["windows.linked"])).await;
    let app = FakeApp::new(1);
    run.plugins.windows().attach(app.clone());
    let plugin = &run.plugin;
    let given = plugin.call(NEW_ENDPOINT, Value::Null).await.unwrap();
    assert_eq!(given["protocol"], cm_proto::PROTOCOL_VERSION);
    let endpoint = given["endpoint"].as_str().unwrap();
    let open = |endpoint: &str| {
        let ask = json!({ "endpoint": endpoint, "title": "Ada's MacBook", "bannerLabel": "Ada" });
        plugin.call(OPEN_LINKED, ask)
    };
    let unknown = open("/elsewhere").await.unwrap_err();
    assert_eq!(unknown.app_code.as_deref(), Some("endpoint_unknown"));
    let missing = open(endpoint).await.unwrap_err();
    assert_eq!(missing.app_code.as_deref(), Some("endpoint_missing"));
    // This test listens there, and not the plugin's own program.
    let _listener = Listener::bind(endpoint.as_ref()).unwrap();
    let refused = open(endpoint).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::Denied);
    assert_eq!(refused.app_code.as_deref(), Some("endpoint_refused"));
    assert_eq!(app.shown(), PluginWindows::default());

    let odd = plugin.call(OPEN_LINKED, json!({ "endpoint": 1 })).await;
    assert_eq!(odd.unwrap_err().code, ErrorCode::Invalid);
    let gone = plugin.call(CLOSE_LINKED, json!({ "id": "5f0c" })).await;
    assert_eq!(gone.unwrap(), Value::Null);
}

#[tokio::test(start_paused = true)]
async fn a_floating_page_shows_above_everything_until_the_plugin_closes_it() {
    let run = with_floating_page().await;
    let app = FakeApp::new(1);
    run.plugins.windows().attach(app.clone());
    let plugin = &run.plugin;
    let mut closed = plugin.subscribe(&[FLOATING_CLOSED]).await.unwrap();
    plugin.call("ui.open", on("storm")).await.unwrap();
    let shown = app.shown().floating;
    assert_eq!(shown.len(), 1);
    assert_eq!(
        (&*shown[0].plugin, &*shown[0].slug, &*shown[0].page),
        (PLUGIN_ID, SLUG, "storm")
    );
    assert_eq!(shown[0].title, "風暴", "in the app's language");
    assert_eq!(
        run.host.published(),
        [],
        "the main window has no part in it"
    );

    // Its other pages show where they always did.
    plugin.call("ui.open", on("panel")).await.unwrap();
    assert_eq!(
        run.host.published(),
        [Event::PluginUiOpen(PluginUiPage {
            plugin: PLUGIN_ID.to_owned(),
            page: "panel".to_owned(),
        })]
    );
    for page in ["panel", "never"] {
        let refused = plugin.call(CLOSE_FLOATING, on(page)).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::Invalid, "{page}");
    }
    for _ in 0..2 {
        let outcome = plugin.call(CLOSE_FLOATING, on("storm")).await;
        assert_eq!(outcome.unwrap(), Value::Null);
    }
    assert!(app.shown().floating.is_empty());
    let (name, json) = next(&mut closed).await;
    assert_eq!(name, FLOATING_CLOSED);
    assert_eq!(
        serde_json::from_str::<Value>(&json).unwrap(),
        json!({ "page": "storm", "reason": "byPlugin" })
    );
    assert!(closed.try_next().is_none(), "once");
}

#[tokio::test(start_paused = true)]
async fn only_the_app_says_that_the_person_closed_a_floating_window() {
    let run = with_floating_page().await;
    let app = FakeApp::new(1);
    run.plugins.windows().attach(app.clone());
    let mut closed = run.plugin.subscribe(&[FLOATING_CLOSED]).await.unwrap();
    run.plugin.call("ui.open", on("storm")).await.unwrap();
    let gone = ClosedFloatingWindow {
        id: app.shown().floating[0].id.clone(),
        reason: FloatingWindowEnd::ByPerson,
    };
    for client in [ClientKind::Cli, ClientKind::Plugin] {
        assert!(floating_gone(&run.plugins, client, &gone).is_err());
    }
    assert_eq!(app.shown().floating.len(), 1);

    floating_gone(&run.plugins, ClientKind::Gui, &gone).unwrap();
    assert!(app.shown().floating.is_empty());
    let (_, json) = next(&mut closed).await;
    assert_eq!(
        serde_json::from_str::<Value>(&json).unwrap(),
        json!({ "page": "storm", "reason": "byPerson" })
    );
}

#[tokio::test(start_paused = true)]
async fn without_an_app_to_show_it_the_plugin_hears_so() {
    let run = with_floating_page().await;
    let app = FakeApp::new(0);
    app.can_open
        .store(false, std::sync::atomic::Ordering::SeqCst);
    run.plugins.windows().attach(app.clone());
    let refused = run.plugin.call("ui.open", on("storm")).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::Unavailable);
    assert_eq!(refused.app_code.as_deref(), Some("app_unreachable"));
    assert!(app.shown().floating.is_empty());
}

#[tokio::test(start_paused = true)]
async fn its_windows_go_when_the_program_ends_and_the_next_one_starts_anew() {
    let mut run = with_floating_page().await;
    let app = FakeApp::new(1);
    run.plugins.windows().attach(app.clone());
    run.plugin.call("ui.open", on("storm")).await.unwrap();
    assert_eq!(app.shown().floating.len(), 1);

    let mut hello = hello(SLUG);
    hello.kind = PluginKind::Native;
    run.launcher.then(Script::Plugin {
        hello,
        answers: lifecycle_answers(),
    });
    run.exit.cancel();
    let next = run.started.recv().await.unwrap().plugin;
    assert!(app.shown().floating.is_empty());
    let mut closed = next.subscribe(&[FLOATING_CLOSED]).await.unwrap();
    next.call("ui.theme", Value::Null).await.unwrap();
    assert!(closed.try_next().is_none(), "that was another program's");
    next.call("ui.open", on("storm")).await.unwrap();
    assert_eq!(app.shown().floating.len(), 1);
}
