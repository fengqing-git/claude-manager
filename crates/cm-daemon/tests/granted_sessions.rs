//! Granted sessions (`docs/plugins.md`〈授權會話〉) through a whole daemon: the program of an
//! official plugin (`tests/programs/plugin.rs`) asks for one, a window of the app allows it, and
//! the program connects to the endpoint and uses the daemon as the other side would. How long
//! each state may last is tested with them (`plugins/grants/tests.rs`).
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;
#[path = "granted_sessions/limits.rs"]
mod limits;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use cm_client::{Client, ConnectOptions, EventStream};
use cm_daemon::Timing;
use cm_daemon::auth::fake::FakeAccountServer;
use cm_daemon::testing::{self, PLUGIN, PLUGIN_PAGE};
use cm_proto::{
    AnswerPluginGrant, ClientKind, ErrorCode, Event, PROTOCOL_VERSION, PluginGrant, PluginGrantEnd,
    PluginGrantLogQuery, PluginGrantRecord, PluginGrantRefusal, PluginGrantState,
    PluginGrantTarget, PluginGrantsChanged, PreferencesPatch, method,
};
use common::login::SIGN_IN;
use common::membership::{self, EMAIL};
use common::{TestDaemon, WAIT, eventually, fast_timing, next_event};
use serde_json::{Value, json};
use tokio::runtime::Runtime;

/// The plugin, whose program does what its tools are told.
struct Plugin {
    /// The data folder of the daemon that runs it.
    data: PathBuf,
}

impl Plugin {
    async fn use_tool(&self, name: &str, arguments: Value) -> Result<Value, String> {
        let answer = testing::use_plugin_tool(&self.data, name, arguments);
        // Longer than a session goes on without a window of the app.
        let answer = tokio::time::timeout(2 * WAIT, answer).await;
        answer.expect("the plugin answers in time").unwrap()
    }

    async fn tool(&self, name: &str, arguments: Value) -> Value {
        self.use_tool(name, arguments).await.unwrap()
    }

    /// It calls the daemon's `name`.
    async fn call(&self, name: &str, params: Value) -> Value {
        self.tool("call", json!({"name": name, "params": params}))
            .await
    }

    /// It asks for a session; answers its id.
    async fn ask(&self) -> String {
        let peer = json!({"peerLabel": "Chen", "peerDetail": "chen@example.com"});
        let asked = self.call("official.sessions.request", peer).await;
        assert_eq!(asked["result"]["protocol"], PROTOCOL_VERSION, "{asked}");
        asked["result"]["grant"].as_str().unwrap().to_owned()
    }

    /// What it hears once its session is in `state`.
    async fn heard(&self, state: &str) -> Value {
        loop {
            let heard = self.tool("heard", Value::Null).await;
            assert!(heard.is_object(), "it hears no more before {state}");
            if heard["state"] == state {
                return heard;
            }
        }
    }

    /// Its program connects to `endpoint`; what the daemon says to its hello.
    async fn connect(&self, endpoint: &Path, protocol: u32) -> Value {
        let arguments = json!({"endpoint": endpoint, "protocol": protocol});
        self.tool("connect", arguments).await
    }

    /// The daemon's answer on one of its connections to the endpoint.
    async fn request(&self, connection: usize, method: &str, params: Value) -> Value {
        let arguments = json!({"connection": connection, "method": method, "params": params});
        self.tool("request", arguments).await
    }
}

struct Setup {
    server: FakeAccountServer,
    daemon: TestDaemon,
    plugin: Plugin,
    /// A window of the app, what it hears, and what keeps it open.
    app: Client,
    events: EventStream,
    app_program: AppProgram,
}

/// Where a window's client runs. Its tasks hold the connection for as long as they live, so it
/// closes with this, as the app's does with the app.
struct AppProgram(Option<Runtime>);

impl Drop for AppProgram {
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}

/// Opens a window of the app, which listens.
async fn window(daemon: &TestDaemon) -> (Client, EventStream, AppProgram) {
    let options = ConnectOptions::existing(ClientKind::Gui, daemon.paths.socket());
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let open = runtime.spawn(async move {
        let app = Client::connect(&options).await.unwrap();
        let events = app.subscribe(None).await.unwrap();
        (app, events)
    });
    let app_program = AppProgram(Some(runtime));
    let (app, events) = open.await.unwrap();
    (app, events, app_program)
}

/// A signed-in daemon with a window of the app open and no plugin yet.
async fn without_plugin(timing: Timing) -> Setup {
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    let daemon = membership::daemon(&server, timing).await;
    let (app, events, app_program) = window(&daemon).await;
    membership::sign_in(&app, &server, EMAIL).await;
    let data = daemon.paths.data_dir().to_owned();
    Setup {
        server,
        daemon,
        plugin: Plugin { data },
        app,
        events,
        app_program,
    }
}

async fn setup() -> Setup {
    setup_with(fast_timing()).await
}

async fn setup_with(timing: Timing) -> Setup {
    let setup = without_plugin(timing).await;
    let permissions = ["sessions.host", "ui"];
    setup.run_plugin(true, &permissions).await.unwrap();
    assert_eq!(
        setup.plugin.tool("listen", Value::Null).await,
        json!({"result": null})
    );
    setup
}

impl Setup {
    async fn run_plugin(&self, is_official: bool, permissions: &[&str]) -> Result<(), String> {
        let folder = self.daemon.dir.path().join("plugin");
        std::fs::create_dir_all(&folder).unwrap();
        let program = folder.join("test-plugin");
        std::fs::copy(env!("CARGO_BIN_EXE_cm-test-plugin"), &program).unwrap();
        testing::run_plugin(&self.plugin.data, &program, is_official, permissions)
            .await
            .unwrap()
    }

    async fn allow(&self, grant: &str) {
        let answer = AnswerPluginGrant {
            grant: grant.to_owned(),
            allow: true,
        };
        self.app
            .call::<method::PluginGrantAnswer>(answer)
            .await
            .unwrap();
    }

    /// A session in use, with one connection: its id and its endpoint.
    async fn in_use(&self) -> (String, PathBuf) {
        let grant = self.plugin.ask().await;
        self.allow(&grant).await;
        let waiting = self.plugin.heard("waiting").await;
        let endpoint = PathBuf::from(waiting["endpoint"].as_str().unwrap());
        let welcome = self.plugin.connect(&endpoint, PROTOCOL_VERSION).await;
        assert_eq!(welcome["welcome"]["protocol"], PROTOCOL_VERSION);
        self.plugin.heard("active").await;
        (grant, endpoint)
    }

    /// The person here ends it.
    async fn end(&self, grant: String) {
        let target = PluginGrantTarget { grant };
        self.app
            .call::<method::PluginGrantEndNow>(target)
            .await
            .unwrap();
    }

    async fn grants(&self) -> Vec<PluginGrant> {
        let answer = self.app.call::<method::PluginGrantsGet>(()).await;
        answer.unwrap().grants
    }

    /// What the window hears of granted sessions once it `matches`.
    async fn shown(
        &mut self,
        matches: impl Fn(&PluginGrantsChanged) -> bool,
    ) -> PluginGrantsChanged {
        let event = next_event(&mut self.events, |event| match event {
            Event::PluginGrantsChanged(changed) => matches(changed),
            _ => false,
        });
        match event.await {
            Event::PluginGrantsChanged(changed) => *changed,
            other => unreachable!("{other:?}"),
        }
    }

    async fn ended(&mut self) -> PluginGrantRecord {
        self.shown(|changed| changed.ended.is_some())
            .await
            .ended
            .unwrap()
    }
}

async fn log(app: &Client) -> Vec<PluginGrantRecord> {
    let everything = PluginGrantLogQuery { limit: None };
    app.call::<method::PluginGrantLogGet>(everything)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_session_lasts_from_the_persons_yes_to_the_end_of_the_plugins_program() {
    let mut setup = setup().await;
    let grant = setup.plugin.ask().await;
    let asking = setup.shown(|changed| !changed.grants.is_empty()).await;
    assert_eq!(asking.grants.len(), 1);
    let shown = &asking.grants[0];
    assert_eq!((&shown.id, shown.plugin.as_str()), (&grant, PLUGIN));
    assert_eq!(shown.peer_label, "Chen");
    assert_eq!(shown.peer_detail.as_deref(), Some("chen@example.com"));
    assert_eq!(
        (shown.state, shown.connected),
        (PluginGrantState::Asking, false)
    );

    // Only a window of the app allows it: not the command line.
    let command_line = setup.daemon.client().await;
    let answer = AnswerPluginGrant {
        grant: grant.clone(),
        allow: true,
    };
    let error = command_line
        .call::<method::PluginGrantAnswer>(answer)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    assert_eq!(error.param("method"), Some("plugin.grantAnswer"));
    setup.allow(&grant).await;
    let waiting = setup.plugin.heard("waiting").await;
    let endpoint = PathBuf::from(waiting["endpoint"].as_str().unwrap());
    let mode = std::fs::metadata(&endpoint).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);

    // Another program of the same person, this test, is turned away without a word.
    let stranger = ConnectOptions::existing(ClientKind::Gui, endpoint.clone());
    assert!(Client::connect(&stranger).await.is_err());
    // So is the plugin's own when it speaks another protocol.
    let other_protocol = PROTOCOL_VERSION + 1;
    assert_eq!(
        setup.plugin.connect(&endpoint, other_protocol).await,
        Value::Null
    );
    assert_eq!(setup.grants().await[0].state, PluginGrantState::Waiting);

    let welcome = setup.plugin.connect(&endpoint, PROTOCOL_VERSION).await;
    assert_eq!(welcome["welcome"]["protocol"], PROTOCOL_VERSION);
    setup.plugin.heard("active").await;
    let used = setup.shown(|changed| changed.grants[0].connected).await;
    assert_eq!(used.grants[0].state, PluginGrantState::Active);

    let listed = setup.plugin.request(0, "folder.list", Value::Null).await;
    assert_eq!(listed["result"], json!([]), "{listed}");
    let itself = json!({"grant": grant, "allow": true});
    for (method, params) in [
        ("system.shutdown", json!({"force": true})),
        ("plugin.grantAnswer", itself.clone()),
        ("plugin.grantAnswer", itself),
        ("plugin.\u{202e}made.up", Value::Null),
    ] {
        let refused = setup.plugin.request(0, method, params).await;
        assert_eq!(refused["error"]["code"], "invalid_request", "{method}");
        assert_eq!(refused["error"]["params"]["reason"], "remote_daemon");
    }
    // The connection goes on after a refusal.
    let status = setup.plugin.request(0, "system.status", Value::Null).await;
    assert!(status["result"].is_object(), "{status}");

    // Its program ends, as when it crashes.
    assert!(setup.plugin.use_tool("quit", Value::Null).await.is_err());
    let ended = setup.ended().await;
    assert_eq!(ended.reason, Some(PluginGrantEnd::PluginStopped));
    assert!(setup.grants().await.is_empty());
    eventually(|| async { !endpoint.exists() }).await;
    eventually(|| async { log(&setup.app).await[0].ended_at.is_some() }).await;
    let records = log(&setup.app).await;
    assert_eq!(records.len(), 1);
    assert_eq!((&records[0].id, records[0].reason), (&grant, ended.reason));
    assert_eq!(records[0].connections, 1);
    let refused = |method: &str, count| PluginGrantRefusal {
        method: method.to_owned(),
        count,
    };
    assert_eq!(
        records[0].refused,
        [
            refused("plugin.grantAnswer", 2),
            refused("plugin.*", 1),
            refused("system.shutdown", 1)
        ]
    );
    setup.daemon.stop().await;
}

#[tokio::test]
async fn the_person_ends_it_and_every_connection_goes() {
    let mut setup = setup().await;
    let (grant, endpoint) = setup.in_use().await;
    // A second connection, for a stream: one that is refused answers and closes.
    setup.plugin.connect(&endpoint, PROTOCOL_VERSION).await;
    setup.plugin.connect(&endpoint, PROTOCOL_VERSION).await;
    let ssh = json!({"instance": "nothing"});
    let stream = setup.plugin.request(1, "ssh.connect", ssh).await;
    assert!(stream["error"].is_object(), "{stream}");

    setup.end(grant.clone()).await;
    assert!(!endpoint.exists(), "it is gone once the call is answered");
    for connection in 0..3 {
        setup
            .plugin
            .tool("closed", json!({"connection": connection}))
            .await;
    }
    assert_eq!(setup.plugin.heard("ended").await["reason"], "byPerson");
    assert_eq!(setup.ended().await.reason, Some(PluginGrantEnd::ByPerson));
    // Nobody connects any more, and the person is asked anew.
    assert_eq!(
        setup.plugin.connect(&endpoint, PROTOCOL_VERSION).await,
        Value::Null
    );
    let again = setup.plugin.ask().await;
    assert_ne!(again, grant);
    assert_eq!(setup.grants().await[0].state, PluginGrantState::Asking);

    // The plugin takes it back.
    let target = json!({"grant": again});
    let taken = setup.plugin.call("official.sessions.end", target).await;
    assert_eq!(taken, json!({"result": null}));
    assert_eq!(setup.ended().await.reason, Some(PluginGrantEnd::ByPlugin));
    setup.daemon.stop().await;
}

#[tokio::test]
async fn whoever_is_let_in_is_no_window_of_the_app_and_hears_nothing_of_plugins() {
    let mut setup = setup().await;
    setup.in_use().await;
    let subscribed = setup.plugin.request(0, "events.subscribe", json!({})).await;
    assert_eq!(subscribed.get("result"), Some(&Value::Null), "{subscribed}");
    let message = json!({"page": PLUGIN_PAGE, "json": "{}"});
    let posted = setup.plugin.call("ui.postMessage", message).await;
    assert_eq!(posted, json!({"result": null}));
    let patch = PreferencesPatch {
        idle_stop_minutes: Some(7),
        ..PreferencesPatch::default()
    };
    setup.app.call::<method::PrefsUpdate>(patch).await.unwrap();
    next_event(&mut setup.events, |event| {
        matches!(event, Event::PluginUiMessage(_))
    })
    .await;
    let until = json!({"connection": 0, "until": "prefs.changed"});
    let heard = setup.plugin.tool("events", until).await;
    let heard: Vec<&str> = heard
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(heard.last(), Some(&"prefs.changed"), "{heard:?}");
    assert!(
        !heard.iter().any(|name| name.starts_with("plugin.")),
        "{heard:?}"
    );

    // With no window left here, the app is opened for what only the person here can answer, and
    // the session does not go on unseen.
    assert!(setup.daemon.apps.requested().is_empty());
    drop(setup.app_program);
    let data = &setup.plugin.data;
    eventually(|| async {
        // Another account each time, as one is heard only so often.
        let account = cm_model::InstanceId::generate();
        testing::open_from_terminal_without_chrome(data, account, SIGN_IN);
        !setup.daemon.apps.requested().is_empty()
    })
    .await;
    assert_eq!(setup.plugin.heard("ended").await["reason"], "appClosed");
    setup.plugin.tool("closed", json!({"connection": 0})).await;
    setup.daemon.stop().await;
}

#[tokio::test]
async fn signing_out_or_stopping_the_daemon_ends_it() {
    let setup = setup().await;
    let (_, endpoint) = setup.in_use().await;
    setup.app.call::<method::AuthLogout>(()).await.unwrap();
    assert_eq!(setup.plugin.heard("ended").await["reason"], "signedOut");
    setup.plugin.tool("closed", json!({"connection": 0})).await;
    eventually(|| async { !endpoint.exists() }).await;
    let peer = json!({"peerLabel": "Chen"});
    let refused = setup.plugin.call("official.sessions.request", peer).await;
    assert_eq!(refused["error"]["code"], "unavailable", "{refused}");
    assert_eq!(refused["error"]["appCode"], "auth_required");

    membership::sign_in(&setup.app, &setup.server, EMAIL).await;
    let (_, endpoint) = setup.in_use().await;
    let folder = setup.daemon.stop().await;
    assert!(!endpoint.exists());
    let daemon = membership::daemon_in(folder, &setup.server, fast_timing()).await;
    let (app, _events, _app_program) = window(&daemon).await;
    let reasons: Vec<_> = log(&app).await.iter().map(|record| record.reason).collect();
    assert_eq!(
        reasons,
        [
            Some(PluginGrantEnd::DaemonStopped),
            Some(PluginGrantEnd::SignedOut)
        ]
    );
    daemon.stop().await;
}

#[tokio::test]
async fn only_an_official_plugin_that_may_gets_one() {
    let setup = without_plugin(fast_timing()).await;
    let error = setup.run_plugin(false, &["ui"]).await.unwrap_err();
    assert!(error.contains("program of its own"), "{error}");

    setup.run_plugin(true, &["ui"]).await.unwrap();
    let peer = json!({"peerLabel": "Chen"});
    let refused = setup.plugin.call("official.sessions.request", peer).await;
    assert_eq!(refused["error"]["code"], "denied", "{refused}");
    let refused = setup.plugin.tool("listen", Value::Null).await;
    assert_eq!(refused["error"]["code"], "denied", "{refused}");
    assert!(setup.grants().await.is_empty());
    setup.daemon.stop().await;
}
