//! Updating a plugin while it runs, through the place plugins really run: the program that ran
//! stops, the new release starts in its place, and a session the plugin hosts and the
//! conversations it opened end with it, unless the update is an automatic one, which waits.

use std::sync::Arc;

use cm_model::Language;
use cm_plugin_channel::official::{SESSIONS_END, SESSIONS_REQUEST};
use jiff::Timestamp;
use serde_json::json;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::Processes;
use crate::events::EventBus;
use crate::plugins::grants::testing::Desk;
use crate::plugins::install::checks::Here;
use crate::plugins::install::fakes::{FakeCompiler, FakeSandboxes, FakeStore, Package};
use crate::plugins::install::testing::{ID, SLUG, TIMING, tier};
use crate::plugins::install::{Installer, Setup};
use crate::plugins::tests::fakes::{FakeHost, FakeLauncher, Started};
use crate::plugins::{PluginState, Plugins};
use crate::update::version::Version;

/// An official plugin with a program of its own, which may host sessions, at `version`.
fn native(version: &str) -> Package {
    let mut package = Package::new(version, 1);
    package.manifest["native"] = json!(true);
    package.document["native"] = json!(true);
    package.document["targets"] = json!(["aarch64-apple-darwin"]);
    package.document["permissions"] = json!(["chat.send", "sessions.host"]);
    tier(&mut package.document, "official");
    package.files.retain(|(path, _)| path != "plugin.wasm");
    package.files.push((
        "bin/aarch64-apple-darwin/weather_helper".into(),
        format!("program {version}").into_bytes(),
    ));
    package
}

/// The plugin installed and running at 1.2.0, with 1.3.0 in the store.
struct Live {
    _folder: tempfile::TempDir,
    host: Arc<FakeHost>,
    plugins: Arc<Plugins>,
    desk: Arc<Desk>,
    started: mpsc::UnboundedReceiver<Started>,
    installer: Arc<Installer>,
    /// The program of 1.2.0.
    first: Started,
}

impl Live {
    async fn running() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let store = Arc::new(FakeStore::default());
        let (launcher, mut started) = FakeLauncher::new();
        let host = FakeHost::new(64);
        let plugins = Arc::new(Plugins::with(host.clone(), launcher));
        let desk = Desk::of(plugins.grants());
        let installer = Installer::new(Setup {
            data_dir: folder.path().to_owned(),
            store: Arc::clone(&store) as _,
            runner: Arc::new(Processes(Arc::clone(&plugins))),
            compiler: Arc::new(FakeCompiler::default()),
            sandboxes: Arc::new(FakeSandboxes::default()),
            events: EventBus::new(),
            language: Box::new(|| Language::En),
            signed_in: true,
            here: Here {
                app: Version::parse("1.0.0").unwrap(),
                target: Some("aarch64-apple-darwin"),
            },
            timing: TIMING,
            clock: Box::new(Timestamp::now),
        });
        installer.recover().await.unwrap();
        tokio::spawn(Arc::clone(&installer).follow_waiting(CancellationToken::new()));
        store.publish(&native("1.2.0"));
        let sha = store.package_now().document.package.sha256;
        installer.install(SLUG, &sha, Vec::new()).await.unwrap();
        let first = started.recv().await.unwrap();
        assert_eq!(plugins.status(ID).unwrap().version, "1.2.0");
        store.publish(&native("1.3.0"));
        Self {
            _folder: folder,
            host,
            plugins,
            desk,
            started,
            installer,
            first,
        }
    }

    /// Asks for a session, which the person allows; its id.
    async fn session(&self) -> String {
        let asked = self
            .first
            .plugin
            .call(SESSIONS_REQUEST, json!({ "peerLabel": "Chen" }))
            .await
            .unwrap();
        let grant = asked["grant"].as_str().unwrap().to_owned();
        self.plugins.grants().answer(&grant, true).unwrap();
        grant
    }

    /// Waits for the program of 1.2.0 to give way to that of 1.3.0.
    async fn replaced(&mut self) {
        let second = self.started.recv().await.unwrap();
        self.first.plugin.closed().await;
        let status = self.plugins.status(ID).unwrap();
        assert_eq!(status.version, "1.3.0");
        assert!(matches!(status.state, PluginState::Running { .. }));
        assert_eq!(second.attempt, 2);
    }
}

#[tokio::test]
async fn updating_by_hand_while_it_runs_runs_the_new_release() {
    let mut live = Live::running().await;
    live.installer.update(ID).await.expect("updated");
    live.replaced().await;
}

#[tokio::test]
async fn an_automatic_update_while_it_runs_runs_the_new_release() {
    let mut live = Live::running().await;
    live.installer.update_all().await;
    live.replaced().await;
}

#[tokio::test]
async fn updating_by_hand_ends_the_session_and_runs_the_new_release() {
    let mut live = Live::running().await;
    live.session().await;
    live.installer.update(ID).await.expect("updated");
    live.replaced().await;
    assert_eq!(live.desk.told(), ["asking", "waiting", "PluginUpdated"]);
    assert!(!live.plugins.grants().hosts(ID));
}

#[tokio::test]
async fn an_automatic_update_waits_for_the_session_to_end() {
    let mut live = Live::running().await;
    let grant = live.session().await;
    live.installer.update_all().await;
    assert_eq!(live.plugins.status(ID).unwrap().version, "1.2.0");
    assert!(live.plugins.grants().hosts(ID));
    assert_eq!(live.desk.told(), ["asking", "waiting"]);

    live.first
        .plugin
        .call(SESSIONS_END, json!({ "grant": grant }))
        .await
        .unwrap();
    live.replaced().await;
    assert_eq!(live.desk.told(), ["asking", "waiting", "ByPlugin"]);
}

#[tokio::test]
async fn an_automatic_update_waits_for_a_conversation_the_plugin_opened() {
    let mut live = Live::running().await;
    live.host.busy.lock().unwrap().push(ID.to_owned());
    live.installer.update_all().await;
    assert_eq!(live.plugins.status(ID).unwrap().version, "1.2.0");

    live.host.busy.lock().unwrap().clear();
    live.replaced().await;
}

#[tokio::test]
async fn updating_by_hand_does_not_wait_for_a_conversation_the_plugin_opened() {
    let mut live = Live::running().await;
    live.host.busy.lock().unwrap().push(ID.to_owned());
    live.installer.update(ID).await.expect("updated");
    live.replaced().await;
    assert!(live.host.busy.lock().unwrap().is_empty(), "ended with it");
}
