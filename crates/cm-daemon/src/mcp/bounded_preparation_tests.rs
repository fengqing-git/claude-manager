//! Preparing a connection must not wait without bound or hold locks while it waits.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use super::*;

struct StuckSecrets {
    values: MemoryStore,
    stuck: Mutex<bool>,
    released: Condvar,
    waiting: AtomicUsize,
}

impl StuckSecrets {
    fn set_stuck(&self, stuck: bool) {
        *self.stuck.lock().unwrap() = stuck;
        self.released.notify_all();
    }
}

impl SecretStore for StuckSecrets {
    fn proxy_credentials(
        &self,
        proxy: cm_model::ProxyId,
    ) -> Result<Option<cm_model::ProxyCredentials>, cm_platform::SecretError> {
        self.values.proxy_credentials(proxy)
    }
    fn set_proxy_credentials(
        &self,
        proxy: cm_model::ProxyId,
        credentials: &cm_model::ProxyCredentials,
    ) -> Result<(), cm_platform::SecretError> {
        self.values.set_proxy_credentials(proxy, credentials)
    }
    fn delete_proxy_credentials(
        &self,
        proxy: cm_model::ProxyId,
    ) -> Result<(), cm_platform::SecretError> {
        self.values.delete_proxy_credentials(proxy)
    }
    fn check_access(&self) -> Result<(), cm_platform::SecretError> {
        self.values.check_access()
    }
    fn mcp_secrets(
        &self,
        server: &str,
    ) -> Result<Option<zeroize::Zeroizing<Vec<u8>>>, cm_platform::SecretError> {
        let mut stuck = self.stuck.lock().unwrap();
        if *stuck {
            self.waiting.fetch_add(1, Ordering::SeqCst);
            while *stuck {
                stuck = self.released.wait(stuck).unwrap();
            }
            self.waiting.fetch_sub(1, Ordering::SeqCst);
        }
        drop(stuck);
        self.values.mcp_secrets(server)
    }
    fn set_mcp_secrets(&self, server: &str, value: &[u8]) -> Result<(), cm_platform::SecretError> {
        self.values.set_mcp_secrets(server, value)
    }
    fn delete_mcp_secrets(&self, server: &str) -> Result<(), cm_platform::SecretError> {
        self.values.delete_mcp_secrets(server)
    }
    fn session_secret(
        &self,
    ) -> Result<Option<zeroize::Zeroizing<Vec<u8>>>, cm_platform::SecretError> {
        self.values.session_secret()
    }
    fn set_session_secret(&self, value: &[u8]) -> Result<(), cm_platform::SecretError> {
        self.values.set_session_secret(value)
    }
    fn delete_session_secret(&self) -> Result<(), cm_platform::SecretError> {
        self.values.delete_session_secret()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stuck_keychain_read_fails_only_its_server_and_holds_no_lock() {
    let fixture = fixture().await;
    let secrets = Arc::new(StuckSecrets {
        values: MemoryStore::new(),
        stuck: Mutex::new(false),
        released: Condvar::new(),
        waiting: AtomicUsize::new(0),
    });
    let host = McpHost::with_environment(
        fixture.home.clone(),
        fixture.store.clone(),
        secrets.clone(),
        ChildRegistry::new(fixture._dir.path().join("pids")),
        Environment::from_pairs([("PATH".into(), "/usr/bin:/bin".into())]),
    );
    // One manual server whose values live in the keychain, which then stops answering.
    host.add(manual_with_secret("keyed")).await.unwrap();
    secrets.set_stuck(true);

    let bridge = AccountBridge::new(fixture.sharing);
    let (pipe, hub) = testing::pipe();
    let (programs, mut started) = mpsc::unbounded_channel();
    let launcher: Arc<dyn Launcher> = Arc::new(FakeLinux(programs));
    let connections = CancellationToken::new();
    let serving = tokio::spawn(serve(
        pipe,
        Arc::clone(&bridge),
        Arc::clone(&host),
        launcher,
        connections.clone(),
    ));
    say(&hub, json!({"ready": 1})).await;

    let cwd = text(&fixture.repo).to_owned();
    tokio::time::sleep(Duration::from_millis(300)).await;
    tokio::time::timeout(
        Duration::from_secs(3),
        host.add(NewMcpServer {
            name: "other".into(),
            transport: cm_proto::NewMcpTransport::Stdio {
                command: "/bin/cat".into(),
                args: Vec::new(),
                env: Default::default(),
            },
        }),
    )
    .await
    .expect("settings changes must not wait for the keychain")
    .unwrap();

    // Servers without keychain values still connect, after a bounded wait.
    for conn in 1..=4 {
        say(
            &hub,
            json!({"open": conn, "nonce": NONCE, "server": "user:echo", "cwd": cwd}),
        )
        .await;
    }
    for _ in 1..=4 {
        let (argv, _attach) = tokio::time::timeout(Duration::from_secs(14), started.recv())
            .await
            .expect("a connection must get through while the keychain is stuck")
            .unwrap();
        assert_eq!(argv[1], "attach");
    }
    // The server whose values are unreadable is refused with the reason.
    let refused = tokio::time::timeout(
        Duration::from_secs(14),
        host.target(fixture.sharing, "manual:keyed", Some(&cwd)),
    )
    .await
    .expect("its refusal must come in bounded time")
    .unwrap_err();
    assert!(refused.contains("keychain"), "{refused}");
    // Every caller shared the one read that is still out.
    assert_eq!(secrets.waiting.load(Ordering::SeqCst), 1);

    secrets.set_stuck(false);
    connections.cancel();
    drop(hub.writes);
    let _ = serving.await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn registration_reads_settings_without_holding_the_accounts_lock() {
    let fixture = fixture().await;
    let secrets = Arc::new(StuckSecrets {
        values: MemoryStore::new(),
        stuck: Mutex::new(false),
        released: Condvar::new(),
        waiting: AtomicUsize::new(0),
    });
    let host = McpHost::with_environment(
        fixture.home.clone(),
        fixture.store.clone(),
        secrets.clone(),
        ChildRegistry::new(fixture._dir.path().join("pids")),
        Environment::from_pairs([("PATH".into(), "/usr/bin:/bin".into())]),
    );
    host.add(manual_with_secret("keyed")).await.unwrap();
    secrets.set_stuck(true);
    let bridge = AccountBridge::new(fixture.sharing);
    let (programs, _started) = mpsc::unbounded_channel();
    let launcher: Arc<dyn Launcher> = Arc::new(FakeLinux(programs));
    let syncing = {
        let host = Arc::clone(&host);
        let bridge = Arc::clone(&bridge);
        tokio::spawn(async move {
            host.sync_registration(&bridge, launcher.as_ref(), None)
                .await
        })
    };
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(secrets.waiting.load(Ordering::SeqCst), 1);
    assert!(
        bridge.registration.try_lock().is_ok(),
        "VM changes must not wait behind a slow keychain read"
    );
    syncing.abort();
    secrets.set_stuck(false);
}
