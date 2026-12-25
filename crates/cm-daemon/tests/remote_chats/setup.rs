//! A signed-in daemon whose conversations run on its own runners, a bridge and a Claude Code
//! the test plays, phone remote control on, and a phone paired through the relay socket of a
//! local front of the fake account server; the daemon can stop and start again on the same data
//! and keychain.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use cm_client::{Client, ConnectOptions};
use cm_daemon::auth::fake::FakeAccountServer;
use cm_daemon::testing::BridgeProgram;
use cm_platform::MemoryStore;
use cm_proto::ClientKind;
use cm_remote::{PushKey, PushMessage, PushMessageKind};
use tempfile::TempDir;

use crate::common::membership::{self, EMAIL};
use crate::common::{TestDaemon, fast_timing, project_dir, ready_instance, share};
use crate::front::Front;
pub use crate::link::PhoneLink;
use crate::phone::Relay;
use crate::served::Served;
use crate::support::Run;

const KEPT: Duration = Duration::from_millis(400);
const TICK: Duration = Duration::from_millis(100);
/// How long a busy computer may take to notify a phone of a card, due five seconds after it came.
const NOTIFIED_WITHIN: Duration = Duration::from_secs(60);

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
        crate::link::relay(&mut self.front).await
    }

    /// Turns phone remote control on, pairs a phone and opens its first session.
    pub async fn pair(&mut self) -> PhoneLink {
        crate::link::pair(&mut self.front, &self.served.app).await
    }

    /// What the front was asked to push to the phone, opened as the phone opens it.
    pub fn pushes(&self, key: &PushKey) -> Vec<PushMessage> {
        crate::link::pushes(&self.front, key)
    }

    /// The notification of an approval that `is_it` takes, waited for.
    pub async fn approval(
        &self,
        phone: &mut PhoneLink,
        is_it: impl Fn(&PushMessage) -> bool,
    ) -> PushMessage {
        let is_one = |message: &PushMessage| message.kind == PushMessageKind::Approval;
        self.notified(phone, |message| is_one(message) && is_it(message))
            .await
    }

    /// The notification of a card that `is_it` takes, waited for.
    pub async fn notified(
        &self,
        phone: &mut PhoneLink,
        is_it: impl Fn(&PushMessage) -> bool,
    ) -> PushMessage {
        let deadline = tokio::time::Instant::now() + NOTIFIED_WITHIN;
        loop {
            let pushed = self.pushes(&phone.push_key).into_iter();
            if let Some(message) = pushed.into_iter().find(&is_it) {
                return message;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "no needs-you notification"
            );
            phone.idle(Duration::from_millis(200)).await;
        }
    }
}
