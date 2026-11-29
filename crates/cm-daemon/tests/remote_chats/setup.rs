//! A signed-in daemon whose conversations run on its own runners, a bridge and a Claude Code
//! the test plays, phone remote control on, and a phone paired through the relay socket of a
//! local front of the fake account server; the daemon can stop and start again on the same data
//! and keychain.

use std::collections::VecDeque;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use cm_client::{Client, ConnectOptions};
use cm_daemon::auth::fake::FakeAccountServer;
use cm_daemon::testing::BridgeProgram;
use cm_platform::MemoryStore;
use cm_proto::{AnswerPairing, ClientKind, PairingView, RemoteLinkState, SetRemoteEnabled, method};
use cm_remote::api::ApiError;
use cm_remote::{Message, PushKey, PushKeyRing, PushMessage, Received};
use serde_json::Value;
use tempfile::TempDir;

use crate::common::membership::{self, EMAIL};
use crate::common::{TestDaemon, WAIT, fast_timing, project_dir, ready_instance, share};
use crate::front::Front;
use crate::phone::{Phone, Relay};
use crate::served::Served;
use crate::support::Run;

const KEPT: Duration = Duration::from_millis(400);
const TICK: Duration = Duration::from_millis(100);

pub struct Computer {
    pub server: FakeAccountServer,
    pub front: Front,
    pub secrets: Arc<MemoryStore>,
    pub served: Served,
    bridge: BridgeProgram,
}

/// Who plays an account's Linux: `claude` (the data folder's `SCRIPTED_CLAUDE`) and each host's
/// bridge.
pub struct Players {
    pub claude: String,
    pub bridge: BridgeProgram,
}

impl Players {
    /// The scripts the test drives (`src/fake_chats/`), keeping what they do in `ctl`.
    pub fn scripted(ctl: &Path) -> Self {
        let claude = std::fs::read_to_string(script("claude.pl"))
            .unwrap()
            .replace("__CTL__", ctl.to_str().unwrap());
        Self {
            claude,
            bridge: scripted_bridges(ctl, None),
        }
    }
}

/// Each host's bridge the test's (`bridge.pl`); given `records`, the bridges leave Claude Code's
/// record of each person's message there, as a real `claude` does.
fn scripted_bridges(ctl: &Path, records: Option<&Path>) -> BridgeProgram {
    let ctl = ctl.to_owned();
    let script = script("bridge.pl");
    let records = records.map(|path| path.to_str().unwrap().to_owned());
    Arc::new(move |host: &str| {
        let folder = ctl.join(&host[..8]);
        std::fs::create_dir_all(folder.join("say")).unwrap();
        let mut program = vec![
            "perl".to_owned(),
            script.to_str().unwrap().to_owned(),
            folder.to_str().unwrap().to_owned(),
        ];
        program.extend(records.clone());
        program
    })
}

fn script(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/fake_chats")
        .join(name)
}

/// The daemon's chats on its own runners, each host's bridge `bridge`.
async fn serve(run: Run, bridge: BridgeProgram) -> Served {
    cm_daemon::testing::run_chats(run.daemon.paths.data_dir(), bridge, KEPT, TICK).unwrap();
    let options = ConnectOptions::existing(ClientKind::Gui, run.daemon.paths.socket());
    let app = Arc::new(Client::connect(&options).await.unwrap());
    Served { run, app }
}

async fn launch(
    dir: TempDir,
    server: &FakeAccountServer,
    front: &Front,
    secrets: &Arc<MemoryStore>,
) -> TestDaemon {
    let config = server.config_at(&front.url());
    membership::daemon_with_config(dir, Arc::clone(secrets), config, fast_timing()).await
}

impl Computer {
    pub async fn start() -> Self {
        Self::start_with(Players::scripted).await
    }

    /// A computer whose accounts' Linux `players` plays, given the control folder.
    pub async fn start_with(players: impl FnOnce(&Path) -> Players) -> Self {
        let server = FakeAccountServer::start().await;
        server.create_user(EMAIL);
        let front = Front::start(server.url()).await;
        let secrets = Arc::new(MemoryStore::new());
        let daemon = launch(TempDir::new().unwrap(), &server, &front, &secrets).await;
        let ctl = TempDir::new().unwrap();
        let Players {
            claude: script,
            bridge,
        } = players(ctl.path());
        let claude = daemon.paths.data_dir().join(cm_daemon::SCRIPTED_CLAUDE);
        std::fs::write(&claude, script).unwrap();
        std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
        let client = daemon.client().await;
        membership::sign_in(&client, &server, EMAIL).await;
        let instance = ready_instance(&client, "Work").await.instance.id;
        let project = project_dir();
        share(&client, project.path(), instance).await;
        let served = serve(
            Run {
                daemon,
                client,
                project,
                ctl,
            },
            Arc::clone(&bridge),
        )
        .await;
        Self {
            server,
            front,
            secrets,
            served,
            bridge,
        }
    }

    pub fn data(&self) -> &Path {
        self.served.run.daemon.paths.data_dir()
    }

    /// From now on the conversations' bridges are the scripted ones, leaving Claude Code's
    /// records in the library the daemon reads, as the played conversations do under a home of
    /// their own; the library. A restart goes back to the players the computer started with.
    pub fn keep_records(&self) -> std::path::PathBuf {
        let library = self
            .served
            .run
            .daemon
            .home()
            .join(".claude")
            .join("projects");
        let bridge = scripted_bridges(self.served.run.ctl.path(), Some(&library));
        cm_daemon::testing::run_chats(self.data(), bridge, KEPT, TICK).unwrap();
        library
    }

    /// Stops the daemon as an update does and starts it again on the same data and keychain.
    pub async fn restart(self) -> Self {
        let Self {
            server,
            mut front,
            secrets,
            served,
            bridge,
        } = self;
        let Served { run, app } = served;
        drop(app);
        let Run {
            daemon,
            client,
            project,
            ctl,
        } = run;
        drop(client);
        let dir = daemon.stop().await;
        // Sockets the stopped daemon opened are of no use to the next one.
        while front.sockets.try_recv().is_ok() {}
        let daemon = launch(dir, &server, &front, &secrets).await;
        let client = daemon.client().await;
        let served = serve(
            Run {
                daemon,
                client,
                project,
                ctl,
            },
            Arc::clone(&bridge),
        )
        .await;
        Self {
            server,
            front,
            secrets,
            served,
            bridge,
        }
    }

    /// The relay socket the daemon opens next, greeted as the relay does.
    pub async fn relay(&mut self) -> Relay {
        let upgraded = tokio::time::timeout(WAIT, self.front.sockets.recv())
            .await
            .expect("the daemon connects in time")
            .expect("a socket");
        let mut relay = Relay {
            socket: upgraded.socket,
            computer: cm_remote::DeviceId::parse(&upgraded.device).unwrap(),
        };
        relay.hello().await;
        relay
    }

    async fn until_connected(&self) {
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let status = self
                .served
                .app
                .call::<method::RemoteStatusGet>(())
                .await
                .unwrap();
            if status.link.state == RemoteLinkState::Connected {
                return;
            }
            assert!(tokio::time::Instant::now() < deadline, "never connected");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Turns phone remote control on, pairs a phone and opens its first session.
    pub async fn pair(&mut self) -> PhoneLink {
        let app = Arc::clone(&self.served.app);
        app.call::<method::RemoteSetEnabled>(SetRemoteEnabled { enabled: true })
            .await
            .unwrap();
        let qr = app.call::<method::RemotePairBegin>(()).await.unwrap();
        let mut relay = self.relay().await;
        self.until_connected().await;
        let mut phone = Phone::new(1);
        // The member's devices as the server lists them, so that no reconciling removes it.
        self.front.recorded().devices.push(phone.device.to_string());
        relay
            .deliver(phone.device, &phone.scan(qr.qr.expose(), &self.front.url()))
            .await;
        // Pairing v2: the computer replies at once, before the person answers.
        phone.read_reply(&relay.next_data().await);
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let status = app.call::<method::RemoteStatusGet>(()).await.unwrap();
            if let Some(PairingView::Requested { check, .. }) = status.pairing {
                assert_eq!(
                    check,
                    phone.check(),
                    "both ends show the code of the whole handshake"
                );
                break;
            }
            assert!(tokio::time::Instant::now() < deadline, "never requested");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let view = app
            .call::<method::RemotePairAnswer>(AnswerPairing {
                allow: true,
                can_use_full_access: false,
            })
            .await
            .unwrap();
        let PairingView::Paired {
            phone: id,
            is_unverified,
            ..
        } = view
        else {
            panic!("paired: {view:?}");
        };
        assert!(!is_unverified, "the simulated runtime verifies the person");
        let grant = phone.finish_pairing(&relay.next_data().await);
        let mut link = PhoneLink {
            relay,
            phone,
            id,
            push_key: grant.push_key,
            events: VecDeque::new(),
        };
        link.connect().await;
        link
    }

    /// What the front was asked to push to the phone, opened as the phone opens it.
    pub fn pushes(&self, key: &PushKey) -> Vec<PushMessage> {
        self.front
            .recorded()
            .pushes
            .iter()
            .map(|push| {
                PushKeyRing::new(key.clone())
                    .open_message(push["payload"].as_str().unwrap())
                    .expect("the phone opens it")
            })
            .collect()
    }
}

/// A paired phone's side of its session.
pub struct PhoneLink {
    pub relay: Relay,
    pub phone: Phone,
    pub id: String,
    pub push_key: PushKey,
    /// Events that came while an answer was awaited: subscription and body.
    pub events: VecDeque<(u64, Value)>,
}

impl PhoneLink {
    /// A new session, then `computer.get`, whose answer it returns.
    pub async fn connect(&mut self) -> Value {
        self.events.clear();
        let described = crate::phone::connect(&mut self.relay, &mut self.phone).await;
        serde_json::from_slice(&described.result.expect("described")).unwrap()
    }

    async fn pong(&mut self) {
        for frame in self.phone.outgoing() {
            self.relay.deliver(self.phone.device, &frame).await;
        }
    }

    /// The next message of the session, pongs sent on the way.
    async fn receive(&mut self) -> Message {
        loop {
            let payload = tokio::time::timeout(WAIT, self.relay.next_data())
                .await
                .expect("the computer says something in time");
            let received = self.phone.receive(&payload);
            self.pong().await;
            if let Some(Received::Message(message)) = received {
                return message;
            }
        }
    }

    /// Calls `method` with `body`; what it answered.
    pub async fn call(&mut self, method: &str, body: Value) -> Result<Value, ApiError> {
        self.pong().await;
        let frame = self.phone.request(method, &body.to_string());
        self.relay.deliver(self.phone.device, &frame).await;
        loop {
            match self.receive().await {
                Message::Response(response) => {
                    return match response.result {
                        Ok(body) => Ok(serde_json::from_slice(&body).unwrap()),
                        Err(error) => Err(ApiError::from_remote(&error)),
                    };
                }
                Message::Event(event) => {
                    let body = serde_json::from_slice(&event.body).unwrap_or_default();
                    self.events.push_back((event.subscription.0, body));
                }
                _ => {}
            }
        }
    }

    /// Calls each of `calls` at once, before any answer came; their answers in that order.
    pub async fn call_many(&mut self, calls: &[(&str, Value)]) -> Vec<Result<Value, ApiError>> {
        self.pong().await;
        let mut ids = Vec::new();
        for (method, body) in calls {
            let frame = self.phone.request(method, &body.to_string());
            ids.push(self.phone.last_request());
            self.relay.deliver(self.phone.device, &frame).await;
        }
        let mut answers: Vec<Option<Result<Value, ApiError>>> = vec![None; calls.len()];
        while answers.iter().any(Option::is_none) {
            match self.receive().await {
                Message::Response(response) => {
                    let Some(at) = ids.iter().position(|id| *id == response.id) else {
                        continue;
                    };
                    answers[at] = Some(match response.result {
                        Ok(body) => Ok(serde_json::from_slice(&body).unwrap()),
                        Err(error) => Err(ApiError::from_remote(&error)),
                    });
                }
                Message::Event(event) => {
                    let body = serde_json::from_slice(&event.body).unwrap_or_default();
                    self.events.push_back((event.subscription.0, body));
                }
                _ => {}
            }
        }
        answers.into_iter().map(Option::unwrap).collect()
    }

    /// The next event of subscription `subscription`.
    pub async fn next_event(&mut self, subscription: u64) -> Value {
        if let Some(at) = self.events.iter().position(|(of, _)| *of == subscription) {
            return self.events.remove(at).unwrap().1;
        }
        loop {
            if let Message::Event(event) = self.receive().await {
                let body = serde_json::from_slice(&event.body).unwrap_or_default();
                if event.subscription.0 == subscription {
                    return body;
                }
                self.events.push_back((event.subscription.0, body));
            }
        }
    }

    /// The next event of the computer's stream `subscription` that `wanted` takes; the ones
    /// before it are passed over.
    pub async fn computer_event(
        &mut self,
        subscription: u64,
        wanted: impl Fn(&Value) -> bool,
    ) -> Value {
        loop {
            let event = self.next_event(subscription).await;
            if wanted(&event) {
                return event;
            }
        }
    }

    /// The conversation's events on `subscription` until one that `wanted` takes, that one
    /// last; each as its body's JSON.
    pub async fn until(
        &mut self,
        subscription: u64,
        wanted: impl Fn(&Value) -> bool,
    ) -> Vec<Value> {
        let mut seen = Vec::new();
        loop {
            let batch = self.next_event(subscription).await;
            for event in batch["events"].as_array().cloned().unwrap_or_default() {
                let body = event["body"].clone();
                let is_wanted = wanted(&body);
                seen.push(body);
                if is_wanted {
                    return seen;
                }
            }
        }
    }

    /// Lets `wait` pass answering the computer's pings, the events kept.
    pub async fn idle(&mut self, wait: Duration) {
        let until = tokio::time::Instant::now() + wait;
        loop {
            let left = until.saturating_duration_since(tokio::time::Instant::now());
            if left.is_zero() {
                return;
            }
            let Ok(payload) = tokio::time::timeout(left, self.relay.next_data()).await else {
                return;
            };
            if let Some(Received::Message(Message::Event(event))) = self.phone.receive(&payload) {
                let body = serde_json::from_slice(&event.body).unwrap_or_default();
                self.events.push_back((event.subscription.0, body));
            }
            self.pong().await;
        }
    }
}
