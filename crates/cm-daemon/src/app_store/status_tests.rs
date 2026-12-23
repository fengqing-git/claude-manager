#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use cm_model::{Preferences, Profile};
use cm_platform::{MemoryStore, Paths, SecretStore};
use cm_proto::{AuthPurpose, Event, SendAuthCode, SignIn, StoreStatus};
use tokio::sync::{broadcast, watch};

use crate::app_store::AppStore;
use crate::auth::fake::{FakeAccountServer, TURNSTILE_TOKEN};
use crate::auth::{Auth, AuthSetup, Membership};
use crate::events::EventBus;
use crate::store_handle::StoreHandle;

const EMAIL: &str = "zoe@example.com";
const PATH: &str = "/v1/store/status";

/// The store's client of a computer nobody has signed in on yet, and its server.
struct Lab {
    _folder: tempfile::TempDir,
    paths: Paths,
    server: FakeAccountServer,
    events: EventBus,
    auth: Arc<Auth>,
    store: Arc<AppStore>,
}

impl Lab {
    async fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let paths = Paths::with_root(Profile::Dev, folder.path().join("data"));
        let server = FakeAccountServer::start().await;
        server.create_user(EMAIL);
        let events = EventBus::new();
        let auth = Auth::open(
            Membership::Server(server.config()),
            AuthSetup {
                paths: &paths,
                secrets: Arc::new(MemoryStore::new()) as Arc<dyn SecretStore>,
                store: StoreHandle::new(cm_store::Store::open_in_memory().unwrap()),
                events: events.clone(),
                preferences: watch::channel(Preferences::default()).1,
            },
        )
        .await;
        let store = AppStore::new(Arc::clone(&auth), events.clone(), &paths);
        Self {
            _folder: folder,
            paths,
            server,
            events,
            auth,
            store,
        }
    }

    async fn sign_in(&self) {
        let sent = SendAuthCode {
            email: EMAIL.into(),
            purpose: AuthPurpose::Login,
            turnstile_token: TURNSTILE_TOKEN.into(),
        };
        self.auth.send_code(sent).await.unwrap();
        let code = self.server.code_for(EMAIL).unwrap();
        let email = EMAIL.into();
        self.auth.login(SignIn { email, code }).await.unwrap();
        self.store.publish_status();
    }

    /// Whether the store shows as open, and whether that is the server's answer.
    fn shown(&self) -> (bool, bool) {
        let status = self.store.status();
        (status.open, status.is_answered)
    }
}

/// What the app's windows were told of the store since `events` was read last.
fn told(events: &mut broadcast::Receiver<Event>) -> Vec<StoreStatus> {
    let mut told = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let Event::StoreChanged(status) = event {
            told.push(status);
        }
    }
    told
}

/// Without telling them apart, the app would say to everyone who signs in for the first time
/// that the store is not open to them.
#[tokio::test]
async fn closed_to_them_is_told_apart_from_never_answered() {
    let lab = Lab::new().await;
    let mut events = lab.events.subscribe();
    assert_eq!(lab.shown(), (false, false), "nobody is signed in");
    lab.sign_in().await;
    assert_eq!(lab.shown(), (false, false), "not asked yet");
    lab.server.fail_next(PATH, "internal");
    lab.store.refresh_status().await;
    assert_eq!(lab.shown(), (false, false), "asked in vain");
    told(&mut events);

    lab.store.refresh_status().await;
    assert_eq!(lab.shown(), (false, true));
    let news = told(&mut events);
    assert_eq!(news.len(), 1, "the app hears of it");
    assert!(news[0].is_answered && !news[0].open);

    let again = AppStore::new(Arc::clone(&lab.auth), EventBus::new(), &lab.paths);
    assert!(again.status().is_answered, "it is kept for the next start");
    lab.auth.logout().await.unwrap();
    assert_eq!(lab.shown(), (false, false), "signed out again");
}

#[tokio::test]
async fn it_has_opened_once_the_server_said_so_of_whoever_is_signed_in() {
    let lab = Lab::new().await;
    let store = Arc::clone(&lab.store);
    let opened = tokio::spawn(async move { store.opened().await });
    lab.sign_in().await;
    lab.store.refresh_status().await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!opened.is_finished(), "it is closed to them");

    lab.server.set_store_open(true);
    lab.store.refresh_status().await;
    let wait = Duration::from_secs(20);
    tokio::time::timeout(wait, opened).await.unwrap().unwrap();
    // To someone it is already open to there is nothing to wait for.
    tokio::time::timeout(wait, lab.store.opened())
        .await
        .unwrap();
}
