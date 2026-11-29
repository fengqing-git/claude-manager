#![allow(clippy::unwrap_used)]

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use ::url::Url;
use cm_model::{Environment, InstanceName, Locale, Profile, Resources, Timezone};
use cm_netstack::{NetConfig, ProxyConfig};
use cm_store::{NewInstanceRecord, Store};
use jiff::Timestamp;

use super::*;

#[path = "encryption_tests.rs"]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod encryption;
#[path = "fingerprint_version_tests.rs"]
mod fingerprint_version;
#[path = "memory_tests.rs"]
mod memory;
#[path = "open_tests.rs"]
mod open;

#[derive(Default)]
struct Counts {
    launches: AtomicUsize,
    opens: AtomicUsize,
    closes: AtomicUsize,
    close_fails: AtomicBool,
    open_fails: AtomicBool,
    pages: std::sync::Mutex<Vec<String>>,
}

struct TestRuntime(Arc<Counts>);
struct TestSession(Arc<Counts>, bool);

struct FailedStartup(Arc<Counts>);

#[async_trait::async_trait]
impl Runtime for FailedStartup {
    async fn availability(&self) -> Result<(), BrowserUnavailableReason> {
        Ok(())
    }

    async fn launch(&self, _launch: Launch) -> Result<Box<dyn Session>, runtime::LaunchFailure> {
        Err(runtime::LaunchFailure {
            reason: BrowserUnavailableReason::IsolationUnavailable,
            retained: Some(Box::new(TestSession(Arc::clone(&self.0), false))),
        })
    }
}

#[async_trait::async_trait]
impl Runtime for TestRuntime {
    async fn availability(&self) -> Result<(), BrowserUnavailableReason> {
        Ok(())
    }

    async fn launch(&self, launch: Launch) -> Result<Box<dyn Session>, runtime::LaunchFailure> {
        let bytes = launch.configuration()?;
        let configuration: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            configuration["account"],
            launch.instance.id.as_uuid().simple().to_string()
        );
        assert_eq!(
            configuration["algorithm"],
            launch.identity.algorithm_version
        );
        assert_eq!(configuration["seed"].as_str().unwrap().len(), 64);
        self.0.launches.fetch_add(1, Ordering::SeqCst);
        self.0.pages.lock().unwrap().push(launch.url.to_string());
        tokio::task::yield_now().await;
        Ok(Box::new(TestSession(Arc::clone(&self.0), true)))
    }
}

#[async_trait::async_trait]
impl Session for TestSession {
    async fn open(&mut self, url: Url) -> Result<(), ApiError> {
        self.0.opens.fetch_add(1, Ordering::SeqCst);
        self.0.pages.lock().unwrap().push(url.to_string());
        if self.0.open_fails.load(Ordering::SeqCst) {
            return Err(ApiError::internal("test IPC failure"));
        }
        Ok(())
    }
    async fn close(&mut self) -> Result<(), ApiError> {
        self.0.closes.fetch_add(1, Ordering::SeqCst);
        if self.0.close_fails.load(Ordering::SeqCst) {
            return Err(ApiError::internal("test close failure"));
        }
        self.1 = false;
        Ok(())
    }
    fn alive(&self) -> bool {
        self.1
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    browsers: Browsers,
    counts: Arc<Counts>,
    store: Store,
    instances: Vec<Instance>,
    network: Arc<NetStack>,
}

#[tokio::test]
async fn observing_a_closed_window_updates_events_and_releases_busy_state() {
    let fixture = Fixture::new();
    fixture.open(0).await;
    let id = fixture.instances[0].id;
    let mut events = fixture.browsers.events.subscribe();
    fixture.browsers.entry(id).await.lock().await.session =
        Some(Box::new(TestSession(Arc::clone(&fixture.counts), false)));
    fixture.browsers.refresh().await;
    assert!(!fixture.browsers.is_busy());
    assert!(
        matches!(events.recv().await.unwrap(), Event::BrowserStatus(status) if status.instance == id && status.state == BrowserState::Stopped)
    );
}

#[tokio::test]
async fn incomplete_startup_cleanup_keeps_ownership_and_prevents_removal() {
    let mut fixture = Fixture::new();
    fixture.counts.close_fails.store(true, Ordering::SeqCst);
    fixture.browsers.runtime = Arc::new(FailedStartup(Arc::clone(&fixture.counts)));
    let status = fixture.open(0).await;
    let id = fixture.instances[0].id;
    assert_eq!(status.state, BrowserState::Failed);
    assert!(fixture.browsers.is_busy());
    assert!(fixture.browsers.remove(id).await.is_err());
    assert!(fixture.browsers.entries.read().await.contains_key(&id));
    fixture.counts.close_fails.store(false, Ordering::SeqCst);
    fixture.browsers.refresh().await;
    assert!(!fixture.browsers.is_busy());
    assert_eq!(
        fixture.browsers.status(id).await.state,
        BrowserState::Stopped
    );
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut browsers = Browsers::new(
            Paths::with_root(Profile::Dev, dir.path().into()),
            EventBus::new(),
        );
        let counts = Arc::new(Counts::default());
        browsers.runtime = Arc::new(TestRuntime(Arc::clone(&counts)));
        let mut store = Store::open_in_memory().unwrap();
        let instances = ["One", "Two", "Three"]
            .into_iter()
            .map(|name| {
                store
                    .create_instance(NewInstanceRecord {
                        id: InstanceId::generate(),
                        name: InstanceName::parse(name).unwrap(),
                        color: None,
                        proxy_id: None,
                        environment: Environment {
                            timezone: Timezone::utc(),
                            locale: Locale::parse("en_US.UTF-8").unwrap(),
                        },
                        resources: Resources::DEFAULT,
                        hardware: cm_model::HardwareProfile::default(),
                        share_sessions: false,
                        sync_host_sessions: false,
                        claude_version: None,
                        created_at: Timestamp::now(),
                    })
                    .unwrap()
            })
            .collect();
        let network = Arc::new(NetStack::new(NetConfig::new(ProxyConfig {
            host: "127.0.0.1".into(),
            port: 1,
            auth: None,
        })));
        Self {
            _dir: dir,
            browsers,
            counts,
            store,
            instances,
            network,
        }
    }

    async fn open(&self, index: usize) -> BrowserStatus {
        self.open_page(index, None).await.unwrap()
    }

    async fn open_page(&self, index: usize, page: Option<&str>) -> Result<BrowserStatus, ApiError> {
        let instance = self.instances[index].clone();
        self.browsers
            .open(
                instance.clone(),
                self.store.browser_identity(instance.id).unwrap(),
                Arc::clone(&self.network),
                page,
                None,
            )
            .await
    }
}

#[tokio::test]
async fn concurrent_opens_reuse_one_window_and_publish_start_then_running() {
    let fixture = Fixture::new();
    assert!(!fixture.browsers.is_busy());
    let mut events = fixture.browsers.events.subscribe();
    let (first, second, third) = tokio::join!(fixture.open(0), fixture.open(0), fixture.open(0));
    assert_eq!(first.state, BrowserState::Running);
    assert_eq!(first, second);
    assert_eq!(first, third);
    assert_eq!(fixture.counts.launches.load(Ordering::SeqCst), 1);
    assert_eq!(fixture.counts.opens.load(Ordering::SeqCst), 0);
    assert!(fixture.browsers.is_busy());
    assert!(
        matches!(events.recv().await.unwrap(), Event::BrowserStatus(status) if status.state == BrowserState::Starting)
    );
    assert!(
        matches!(events.recv().await.unwrap(), Event::BrowserStatus(status) if status.state == BrowserState::Running)
    );
    fixture.browsers.shutdown().await.unwrap();
    assert!(!fixture.browsers.is_busy());
}

#[tokio::test]
async fn only_a_requested_page_is_ever_opened() {
    let fixture = Fixture::new();
    assert_eq!(fixture.open(0).await.state, BrowserState::Running);
    assert_eq!(fixture.open(0).await.state, BrowserState::Running);
    assert_eq!(*fixture.counts.pages.lock().unwrap(), ["about:blank"]);
    fixture
        .open_page(0, Some("https://claude.ai/oauth/authorize?state=x"))
        .await
        .unwrap();
    assert!(
        fixture
            .open_page(0, Some("file:///etc/passwd"))
            .await
            .is_err()
    );
    fixture
        .open_page(1, Some("https://example.com/"))
        .await
        .unwrap();
    assert_eq!(
        *fixture.counts.pages.lock().unwrap(),
        [
            "about:blank",
            "https://claude.ai/oauth/authorize?state=x",
            "https://example.com/"
        ]
    );
    assert_eq!(fixture.counts.launches.load(Ordering::SeqCst), 2);
    assert_eq!(fixture.counts.opens.load(Ordering::SeqCst), 1);
    fixture.browsers.shutdown().await.unwrap();
}

#[tokio::test]
async fn closing_and_removing_one_account_preserves_the_others_and_all_profiles() {
    let fixture = Fixture::new();
    for index in 0..3 {
        fixture.open(index).await;
    }
    let first = fixture.instances[0].id;
    let profile = fixture.browsers.paths.instance_dir(first).join("browser");
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::write(profile.join("History"), b"retained history fixture").unwrap();
    fixture.browsers.remove(first).await.unwrap();
    assert_eq!(
        fixture.browsers.status(first).await.state,
        BrowserState::Stopped
    );
    assert_eq!(
        fixture.browsers.status(fixture.instances[1].id).await.state,
        BrowserState::Running
    );
    assert_eq!(
        std::fs::read(profile.join("History")).unwrap(),
        b"retained history fixture"
    );
    fixture.browsers.shutdown().await.unwrap();
    assert_eq!(fixture.counts.closes.load(Ordering::SeqCst), 3);
    let result = fixture
        .browsers
        .open(
            fixture.instances[0].clone(),
            fixture.store.browser_identity(first).unwrap(),
            Arc::clone(&fixture.network),
            None,
            None,
        )
        .await;
    assert!(result.is_err());
    assert_eq!(fixture.counts.launches.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn losing_a_proxy_closes_the_session_before_reporting_blocked() {
    let fixture = Fixture::new();
    fixture.open(0).await;
    let status = fixture
        .browsers
        .blocked(
            fixture.instances[0].id,
            BrowserUnavailableReason::ProxyUnavailable,
        )
        .await;
    assert_eq!(status.state, BrowserState::Blocked);
    assert_eq!(
        status.unavailable,
        Some(BrowserUnavailableReason::ProxyUnavailable)
    );
    assert_eq!(fixture.counts.closes.load(Ordering::SeqCst), 1);
    fixture.open(0).await;
    assert_eq!(fixture.counts.launches.load(Ordering::SeqCst), 2);
    fixture.browsers.shutdown().await.unwrap();
}

#[tokio::test]
async fn unsuccessful_close_keeps_ownership_and_shutdown_attempts_every_account() {
    let fixture = Fixture::new();
    for index in 0..3 {
        fixture.open(index).await;
    }
    fixture.counts.close_fails.store(true, Ordering::SeqCst);
    assert!(fixture.browsers.shutdown().await.is_err());
    assert!(fixture.browsers.is_busy());
    assert_eq!(fixture.counts.closes.load(Ordering::SeqCst), 3);
    assert_eq!(
        fixture.browsers.status(fixture.instances[0].id).await.state,
        BrowserState::Failed
    );
    fixture.counts.close_fails.store(false, Ordering::SeqCst);
    fixture.browsers.shutdown().await.unwrap();
    assert_eq!(fixture.counts.closes.load(Ordering::SeqCst), 6);
}

#[tokio::test]
async fn an_ipc_failure_is_visible_and_the_next_open_replaces_the_failed_session() {
    let fixture = Fixture::new();
    fixture.open(0).await;
    fixture.counts.open_fails.store(true, Ordering::SeqCst);
    let first = fixture.instances[0].clone();
    assert!(
        fixture
            .open_page(0, Some("https://example.com/"))
            .await
            .is_err()
    );
    assert_eq!(
        fixture.browsers.status(first.id).await.state,
        BrowserState::Failed
    );
    fixture.counts.open_fails.store(false, Ordering::SeqCst);
    assert_eq!(fixture.open(0).await.state, BrowserState::Running);
    assert_eq!(fixture.counts.launches.load(Ordering::SeqCst), 2);
    assert_eq!(fixture.counts.closes.load(Ordering::SeqCst), 1);
    fixture.network.clear_proxy();
    assert_eq!(fixture.open(0).await.state, BrowserState::Blocked);
    assert_eq!(fixture.counts.closes.load(Ordering::SeqCst), 2);
    fixture.browsers.shutdown().await.unwrap();
}

#[tokio::test]
async fn native_configuration_carries_account_regions_and_proxy_coordinates() {
    let fixture = Fixture::new();
    for (locale, timezone, language) in [
        ("en_US.UTF-8", "America/New_York", "en-US"),
        ("zh_TW.UTF-8", "Asia/Taipei", "zh-TW"),
        ("de_DE.UTF-8", "Europe/Berlin", "de-DE"),
    ] {
        let mut instance = fixture.instances[0].clone();
        instance.environment = Environment {
            locale: Locale::parse(locale).unwrap(),
            timezone: Timezone::parse(timezone).unwrap(),
        };
        let mut launch = runtime::Launch {
            encryption_key: None,
            local: None,
            profile: fixture
                .browsers
                .paths
                .instance_dir(instance.id)
                .join("browser"),
            identity: fixture.store.browser_identity(instance.id).unwrap(),
            instance,
            network: Arc::clone(&fixture.network),
            url: "https://example.com/".parse().unwrap(),
            location: None,
            ui_language: None,
        };
        let config: serde_json::Value =
            serde_json::from_slice(&launch.configuration().unwrap()).unwrap();
        assert_eq!(
            config.as_object().unwrap().len(),
            if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
                14
            } else {
                13
            }
        );
        assert_eq!(config["language"], language);
        assert_eq!(config["timezone"], timezone);
        assert!(config["geo_latitude"].is_null());
        assert!(config["geo_longitude"].is_null());
        assert!(config["geo_accuracy"].is_null());
        launch.location = Some(location::BrowserLocation {
            latitude: 25.033,
            longitude: 121.5654,
            accuracy: 100_000.0,
        });
        let config: serde_json::Value =
            serde_json::from_slice(&launch.configuration().unwrap()).unwrap();
        assert_eq!(config["geo_latitude"], 25.033);
        assert_eq!(config["geo_longitude"], 121.5654);
        assert_eq!(config["geo_accuracy"], 100_000.0);
        launch.location.as_mut().unwrap().latitude = f64::NAN;
        assert!(launch.configuration().is_err());
    }
}

#[tokio::test]
async fn mcp_reuses_the_account_browser_without_navigating_existing_tabs() {
    let fixture = Fixture::new();
    let first = fixture.open(0).await;
    let instance = fixture.instances[0].clone();
    let identity = fixture.store.browser_identity(instance.id).unwrap();
    let permit = fixture.browsers.begin_open().await.unwrap();
    let status = permit
        .ensure(instance, identity, Arc::clone(&fixture.network), None)
        .await
        .unwrap();
    assert_eq!(status.state, BrowserState::Running);
    assert_eq!(status.instance, first.instance);
    assert_eq!(fixture.counts.launches.load(Ordering::SeqCst), 1);
    assert_eq!(fixture.counts.opens.load(Ordering::SeqCst), 0);
}
