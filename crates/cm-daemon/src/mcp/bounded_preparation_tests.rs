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

    // The built-in browser server no longer holds the settings lock while it waits.
    let cwd = text(&fixture.repo).to_owned();
    let browser = {
        let host = Arc::clone(&host);
        let cwd = cwd.clone();
        let lonely = fixture.lonely;
        tokio::spawn(async move { host.target(lonely, devtools::ID, Some(&cwd)).await })
    };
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
    let _ = tokio::time::timeout(Duration::from_secs(14), browser).await;

    secrets.set_stuck(false);
    connections.cancel();
    drop(hub.writes);
    let _ = serving.await;
}

#[tokio::test]
async fn the_browser_check_after_preparation_sees_revocations_and_waits_for_the_lock() {
    let fixture = fixture().await;
    let host = Arc::clone(&fixture.host);
    let instance = fixture.sharing;
    let roots: Vec<Folder> = fixture
        .store
        .call(|store| store.list_folders())
        .await
        .unwrap()
        .into_iter()
        .filter(|record| record.instances.contains(&instance))
        .map(|record| record.folder)
        .collect();
    assert_eq!(roots.len(), 1);

    let refused = host.browser_epoch(instance, &roots).await.unwrap_err();
    assert!(refused.contains("turned off"), "{refused}");
    host.set_enabled(devtools::ID, instance, true)
        .await
        .unwrap();
    let epoch = host.browser_epoch(instance, &roots).await.unwrap();
    assert_eq!(epoch, host.devtools.epoch(instance));

    // A folder that is not shared with this account any more.
    let mut gone = roots[0].clone();
    gone.id = cm_model::FolderId::generate();
    let refused = host
        .browser_epoch(instance, std::slice::from_ref(&gone))
        .await
        .unwrap_err();
    assert!(refused.contains("shared folders changed"), "{refused}");

    // A settings change in progress is waited for, then its result is seen.
    let held = host.mutation().await;
    let checking = {
        let host = Arc::clone(&host);
        let roots = roots.clone();
        tokio::spawn(async move { host.browser_epoch(instance, &roots).await })
    };
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!checking.is_finished());
    host.devtools.stop(instance);
    fixture
        .store
        .call(move |store| store.set_mcp_opted_in(devtools::ID, instance, false))
        .await
        .unwrap();
    drop(held);
    let refused = checking.await.unwrap().unwrap_err();
    assert!(refused.contains("turned off"), "{refused}");
    assert_ne!(host.devtools.epoch(instance), epoch);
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
