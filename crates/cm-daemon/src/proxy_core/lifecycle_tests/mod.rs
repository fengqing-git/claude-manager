//! The supervisor with a fake engine: this test program itself, started through a small
//! script, reads the configuration on stdin and serves SOCKS5 on its inbound like the engine.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_netstack::{NetConfig, NetStack};

use super::*;

mod fake_engine;

const MODE: &str = "FAKE_ENGINE_MODE";
const MARKER: &str = "FAKE_ENGINE_MARKER";
const FRAGMENT: &str = r#"{"outbounds":[{"tag":"proxy","protocol":"vless","settings":{"vnext":[{"address":"node.invalid","port":443,"users":[{"id":"0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0","encryption":"none"}]}]}}]}"#;
const SECRET: &str = "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0";

struct Fixture {
    dir: tempfile::TempDir,
    cores: ProxyCores,
}

impl Fixture {
    fn new(mode: &str, idle: Duration) -> Self {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::create_dir(dir.path().join("pids")).unwrap();
        let script = dir.path().join("engine");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nexport {MODE}='{mode}' {MARKER}='{}'\nexec '{}' --ignored --exact proxy_core::lifecycle_tests::fake_engine::fake_engine --nocapture -q\n",
                dir.path().join("marker").display(),
                std::env::current_exe().unwrap().display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let cores = ProxyCores::with(
            Launcher {
                program: Program::At(script),
                children: Some(ChildRegistry::new(dir.path().join("pids"))),
                work_dir: dir.path().to_owned(),
            },
            idle,
            CancellationToken::new(),
        );
        Self { dir, cores }
    }

    async fn lease(&self, owner: Owner, node: u8) -> Result<Endpoint, ApiError> {
        let key = CoreKey {
            owner,
            node: [node; 32],
        };
        self.cores
            .acquire_node(key, Node::from_fragment(FRAGMENT))
            .await
    }

    /// The engines running now, from their records.
    fn pids(&self) -> Vec<u32> {
        let mut pids: Vec<u32> = std::fs::read_dir(self.dir.path().join("pids"))
            .unwrap()
            .filter_map(Result::ok)
            .filter_map(|entry| {
                entry
                    .path()
                    .file_stem()
                    .and_then(|stem| stem.to_str()?.parse().ok())
            })
            .collect();
        pids.sort_unstable();
        pids
    }

    fn marker(&self) -> PathBuf {
        self.dir.path().join("marker")
    }
}

fn proxy() -> Owner {
    Owner::Proxy(ProxyId::generate())
}

async fn until(limit: Duration, condition: impl Fn() -> bool) -> bool {
    let deadline = tokio::time::Instant::now() + limit;
    while tokio::time::Instant::now() < deadline {
        if condition() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    condition()
}

fn is_alive(pid: u32) -> bool {
    nix::sys::signal::kill(
        nix::unistd::Pid::from_raw(i32::try_from(pid).unwrap()),
        None,
    )
    .is_ok()
}

fn kill(pid: u32) {
    nix::sys::signal::kill(
        nix::unistd::Pid::from_raw(i32::try_from(pid).unwrap()),
        nix::sys::signal::Signal::SIGKILL,
    )
    .unwrap();
}

async fn connects(config: &ProxyConfig) -> bool {
    cm_netstack::Socks5::new(config.clone())
        .connect_domain("destination.invalid", 80)
        .await
        .is_ok()
}

#[tokio::test]
async fn one_core_serves_every_user_of_a_proxy_and_node() {
    let fixture = Fixture::new("serve", Duration::from_secs(30));
    let owner = proxy();
    let first = fixture.lease(owner, 1).await.unwrap();
    let second = fixture.lease(owner, 1).await.unwrap();
    assert_eq!(first.config, second.config);
    assert_eq!(first.kind(), ProxyKind::Relay);
    assert_eq!(
        first.lease.as_ref().unwrap().core_id(),
        second.lease.as_ref().unwrap().core_id()
    );
    assert_eq!(fixture.pids().len(), 1);
    assert_eq!(first.config.host, "127.0.0.1");
    assert!(connects(&first.config).await);

    let other_node = fixture.lease(owner, 2).await.unwrap();
    let other_proxy = fixture.lease(proxy(), 1).await.unwrap();
    assert_ne!(other_node.config, first.config);
    assert_ne!(other_proxy.config, first.config);
    assert_eq!(fixture.pids().len(), 3);
    assert_eq!(fixture.cores.shared.running(), 3);
}

#[tokio::test]
async fn an_unused_core_stops_after_the_idle_time_unless_someone_comes_back() {
    let fixture = Fixture::new("serve", Duration::from_millis(400));
    let owner = proxy();
    let first = fixture.lease(owner, 1).await.unwrap();
    let core = first.lease.as_ref().unwrap().core_id();
    let pid = fixture.pids()[0];
    drop(first);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let again = fixture.lease(owner, 1).await.unwrap();
    assert_eq!(again.lease.as_ref().unwrap().core_id(), core);
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(is_alive(pid), "a held core keeps running");

    drop(again);
    assert!(until(Duration::from_secs(5), || fixture.pids().is_empty()).await);
    assert!(until(Duration::from_secs(2), || !is_alive(pid)).await);
    assert_eq!(fixture.cores.shared.running(), 0);
    let fresh = fixture.lease(owner, 1).await.unwrap();
    assert_ne!(fresh.lease.as_ref().unwrap().core_id(), core);
}

#[tokio::test]
async fn drafts_get_private_cores_that_stop_with_their_lease() {
    let fixture = Fixture::new("serve", Duration::from_secs(30));
    let first = fixture.lease(Owner::Draft(1), 1).await.unwrap();
    let second = fixture.lease(Owner::Draft(2), 1).await.unwrap();
    assert_ne!(first.config, second.config);
    assert_eq!(fixture.pids().len(), 2);
    drop(first);
    assert!(until(Duration::from_secs(5), || fixture.pids().len() == 1).await);
    drop(second);
    assert!(until(Duration::from_secs(5), || fixture.pids().is_empty()).await);
}

#[tokio::test]
async fn a_crashed_core_starts_again_elsewhere_and_holders_follow_it() {
    let fixture = Fixture::new("serve", Duration::from_secs(30));
    let endpoint = fixture.lease(proxy(), 1).await.unwrap();
    let lease = endpoint.lease.as_ref().unwrap();
    let mut watch = lease.watch();
    let net = Arc::new(NetStack::new(NetConfig::with_kind(
        endpoint.config.clone(),
        endpoint.kind(),
    )));
    net.probe().await.expect("the first launch answers");
    let old = fixture.pids()[0];

    kill(old);
    let moved = tokio::time::timeout(Duration::from_secs(10), watch.moved(&endpoint.config))
        .await
        .unwrap()
        .expect("the core starts again");
    assert_ne!(moved, endpoint.config);
    assert!(!connects(&endpoint.config).await, "the old inbound is gone");
    assert!(connects(&moved).await);
    let pids = fixture.pids();
    assert_eq!(pids.len(), 1);
    assert_ne!(pids[0], old);

    // A gateway that follows its core works again on its own.
    let second = fixture.lease(proxy(), 3).await.unwrap();
    let before = second.config.clone();
    let followed = Arc::new(NetStack::new(NetConfig::with_kind(
        before.clone(),
        second.kind(),
    )));
    follow(&followed, second);
    followed.probe().await.expect("the second core answers");
    let pid = *fixture.pids().iter().find(|pid| **pid != pids[0]).unwrap();
    kill(pid);
    let probed = async {
        loop {
            if !fixture.pids().contains(&pid) && followed.probe().await.is_ok() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), probed)
        .await
        .expect("the follower moved the gateway to the new inbound");
    assert!(!connects(&before).await);
    drop(followed);
    drop(net);
}

#[tokio::test]
async fn a_core_nobody_holds_is_not_started_again_after_a_crash() {
    let fixture = Fixture::new("serve", Duration::from_secs(30));
    let endpoint = fixture.lease(proxy(), 1).await.unwrap();
    let mut watch = endpoint.lease.as_ref().unwrap().watch();
    let config = endpoint.config.clone();
    drop(endpoint);
    kill(fixture.pids()[0]);
    let moved = tokio::time::timeout(Duration::from_secs(5), watch.moved(&config))
        .await
        .unwrap();
    assert!(moved.is_none());
    assert!(until(Duration::from_secs(2), || fixture.pids().is_empty()).await);
    assert_eq!(fixture.cores.shared.running(), 0);
}

#[tokio::test]
async fn a_refused_configuration_fails_without_repeating_the_engine_s_words() {
    let fixture = Fixture::new("refuse", Duration::from_secs(30));
    let error = fixture.lease(proxy(), 1).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::ProxyCoreFailed);
    let shown = format!("{error:?}");
    assert!(!shown.contains(SECRET), "{shown}");
    assert!(fixture.pids().is_empty());
    assert_eq!(fixture.cores.shared.running(), 0);
}

#[tokio::test]
async fn a_port_taken_in_the_meantime_is_tried_again_elsewhere() {
    let fixture = Fixture::new("port-once", Duration::from_secs(30));
    let endpoint = fixture.lease(proxy(), 1).await.unwrap();
    assert!(fixture.marker().exists());
    assert!(connects(&endpoint.config).await);
}

#[tokio::test]
async fn an_engine_that_never_answers_is_stopped() {
    let fixture = Fixture::new("silent", Duration::from_secs(30));
    let error = fixture.lease(proxy(), 1).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::ProxyCoreFailed);
    assert!(fixture.pids().is_empty());
}

#[tokio::test]
async fn the_engine_gets_an_empty_environment() {
    let fixture = Fixture::new("env", Duration::from_secs(30));
    let _endpoint = fixture.lease(proxy(), 1).await.unwrap();
    let names = std::fs::read_to_string(fixture.marker()).unwrap();
    for inherited in ["HOME", "USER", "LOGNAME", "TMPDIR", "CARGO_TARGET_DIR"] {
        assert!(!names.lines().any(|name| name == inherited), "{names}");
    }
}

#[tokio::test]
async fn a_missing_program_is_proxy_core_failed() {
    let cores = ProxyCores::with(
        Launcher {
            program: Program::At(Path::new("/nonexistent/xray").to_owned()),
            children: None,
            work_dir: std::env::temp_dir(),
        },
        IDLE,
        CancellationToken::new(),
    );
    assert!(!cores.is_installed());
    let key = CoreKey {
        owner: proxy(),
        node: [1; 32],
    };
    let error = cores
        .acquire_node(key, Node::from_fragment(FRAGMENT))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::ProxyCoreFailed);
    assert_eq!(
        ProxyCores::unavailable()
            .acquire_node(key, Node::from_fragment(FRAGMENT))
            .await
            .unwrap_err()
            .code,
        ErrorCode::ProxyCoreFailed
    );
}

#[tokio::test]
async fn stopping_all_ends_every_core_for_good() {
    let fixture = Fixture::new("serve", Duration::from_secs(30));
    let first = fixture.lease(proxy(), 1).await.unwrap();
    let _second = fixture.lease(proxy(), 2).await.unwrap();
    let mut watch = first.lease.as_ref().unwrap().watch();
    let pids = fixture.pids();
    assert_eq!(pids.len(), 2);
    fixture.cores.stop_all();
    assert!(watch.moved(&first.config).await.is_none());
    assert!(until(Duration::from_secs(5), || fixture.pids().is_empty()).await);
    for pid in pids {
        assert!(until(Duration::from_secs(2), || !is_alive(pid)).await);
    }
}

#[tokio::test]
async fn socks5_proxies_need_no_core() {
    let fixture = Fixture::new("serve", Duration::from_secs(30));
    let config = ProxyConfig {
        host: "proxy.invalid".into(),
        port: 1080,
        auth: None,
    };
    let endpoint = fixture
        .cores
        .proxy_endpoint(ProxyId::generate(), Upstream::Socks(config.clone()))
        .await
        .unwrap();
    assert_eq!(endpoint.config, config);
    assert!(endpoint.lease.is_none());
    assert_eq!(endpoint.kind(), ProxyKind::Server);
    assert!(fixture.pids().is_empty());
}
