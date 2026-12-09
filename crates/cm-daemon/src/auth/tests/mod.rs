//! The sign-in against the fake server in this process, where a test can say when the computer
//! sleeps and wakes and turn the time of day forward: renewals around sleep, and what the
//! sign-in screen is told when the server ends a sign-in.

mod ended;
mod sleep;

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use cm_model::Language;
use cm_platform::{MemoryStore, SecretStore};
use cm_proto::{AuthPurpose, SendAuthCode, SignIn};
use jiff::SignedDuration;
use tempfile::TempDir;
use tokio::sync::watch;
use uuid::Uuid;

use super::client::Http;
use super::fake::{FakeAccountServer, TURNSTILE_TOKEN};
use super::service::{AuthFiles, Remote, RemoteParts};
use super::session::SessionStore;
use super::wake::WallClock;
use super::{Intervals, device};
use crate::events::EventBus;
use crate::store_handle::StoreHandle;

const EMAIL: &str = "zoe@example.com";
const REFRESH: &str = "/v1/auth/refresh";
const DEVICE: Uuid = Uuid::from_u128(0x6f1c_1c0e_6d5e_4b8f_9d61_0d8f_3c1e_2a10);

/// The time of day as the daemon reads it, ahead of the real one by what the test says slept.
#[derive(Clone, Default)]
struct Clock {
    ahead: Arc<Mutex<Duration>>,
}

impl Clock {
    fn sleep_for(&self, duration: Duration) {
        *self.ahead.lock().unwrap_or_else(PoisonError::into_inner) += duration;
    }

    fn wall(&self) -> WallClock {
        let ahead = Arc::clone(&self.ahead);
        Arc::new(move || SystemTime::now() + *ahead.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

struct Setup {
    server: FakeAccountServer,
    remote: Arc<Remote>,
    secrets: Arc<MemoryStore>,
    store: StoreHandle,
    clock: Clock,
    intervals: Intervals,
    folder: TempDir,
}

/// The renewal limit stays far beyond what any test waits for, as 90 seconds are in the app.
fn intervals() -> Intervals {
    Intervals {
        renewal_limit: Duration::from_secs(60),
        ..Intervals::default()
    }
}

async fn open(
    server: &FakeAccountServer,
    secrets: &Arc<MemoryStore>,
    store: &StoreHandle,
    folder: &Path,
    clock: &Clock,
    intervals: Intervals,
) -> Remote {
    let config = server.config().with_intervals(intervals);
    let device = device::describe(DEVICE);
    let http = Http::new(config.clone(), device.id.clone(), Arc::new(|| "en")).unwrap();
    Remote::open(RemoteParts {
        minimum: Arc::new(watch::Sender::new(None)),
        team_browser: Arc::new(watch::Sender::new(false)),
        interface_language: Arc::new(|| Language::En),
        http,
        device,
        sessions: SessionStore::new(Arc::clone(secrets) as Arc<dyn SecretStore>),
        store: store.clone(),
        events: EventBus::new(),
        files: AuthFiles {
            state: folder.join("auth").join("state.json"),
            avatar: folder.join("cache").join("avatar.json"),
            ended: folder.join("auth").join("ended.json"),
        },
        intervals: config.intervals(),
        clock: clock.wall(),
    })
    .await
}

/// Signed in to a server whose access tokens are always due for renewal: they last less than
/// the margin the daemon renews them by.
async fn signed_in_with(intervals: Intervals) -> Setup {
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    server.set_access_ttl(SignedDuration::from_secs(5));
    let secrets = Arc::new(MemoryStore::new());
    let store = StoreHandle::new(cm_store::Store::open_in_memory().unwrap());
    let folder = TempDir::new().unwrap();
    let clock = Clock::default();
    let remote = open(&server, &secrets, &store, folder.path(), &clock, intervals).await;
    sign_in(&remote, &server).await;
    Setup {
        server,
        remote: Arc::new(remote),
        secrets,
        store,
        clock,
        intervals,
        folder,
    }
}

async fn sign_in(remote: &Remote, server: &FakeAccountServer) {
    remote
        .send_code(SendAuthCode {
            email: EMAIL.into(),
            purpose: AuthPurpose::Login,
            turnstile_token: TURNSTILE_TOKEN.into(),
        })
        .await
        .unwrap();
    let code = server.code_for(EMAIL).unwrap();
    remote
        .login(SignIn {
            email: EMAIL.into(),
            code,
        })
        .await
        .unwrap();
    assert!(remote.is_signed_in());
}

async fn signed_in() -> Setup {
    signed_in_with(intervals()).await
}

impl Setup {
    /// The sign-in the secret store holds.
    fn kept(&self) -> Option<Vec<u8>> {
        self.secrets
            .session_secret()
            .unwrap()
            .map(|secret| secret.to_vec())
    }

    fn requests(&self) -> Vec<String> {
        self.server
            .requests()
            .into_iter()
            .map(|request| request.path)
            .collect()
    }

    fn renewals(&self) -> usize {
        self.requests()
            .iter()
            .filter(|path| *path == REFRESH)
            .count()
    }

    /// The daemon started again on what this one kept.
    async fn reopen(&self) -> Remote {
        open(
            &self.server,
            &self.secrets,
            &self.store,
            self.folder.path(),
            &self.clock,
            self.intervals,
        )
        .await
    }
}

/// Waits up to five seconds for `check`.
async fn until(check: impl Fn() -> bool) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !check() {
        assert!(tokio::time::Instant::now() < deadline, "timed out");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
