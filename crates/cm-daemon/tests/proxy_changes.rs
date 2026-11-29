//! A running account's proxy changes: its network switches at once, and an account whose proxy
//! cannot be used any more reaches nothing and says why. Linux asks the gateway's DNS, which
//! only the account's proxy can answer, so the mock proxies show where its traffic goes.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use cm_client::Client;
use cm_instance::testing::{MockSocks, SocksReply};
use cm_model::{ProxyCredentials, ProxyId};
use cm_platform::{SecretError, SecretStore};
use cm_proto::method;
use cm_proto::{
    CredentialsChange, ErrorCode, InstancePatch, InstanceState, InstanceStatus, InstanceTarget,
    NewProxy, ProxyPatch, StartInstance, UpdateInstance, UpdateProxy,
};
use common::create_instance;
use common::real::RealDaemon;
use zeroize::Zeroizing;

const SERVFAIL: u8 = 2;

async fn start(client: &Client) {
    let status = client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    assert_eq!(status.state, InstanceState::Running);
}

async fn status(client: &Client) -> InstanceStatus {
    client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap()
        .status
}

/// CONNECTs a proxy received for DNS resolvers.
fn dns_connects(socks: &MockSocks) -> usize {
    socks
        .connects()
        .iter()
        .filter(|connect| connect.port == 53)
        .count()
}

/// A second mock proxy that answers for the resolvers too.
async fn second_proxy() -> MockSocks {
    let socks = MockSocks::start().await;
    socks.reply("8.8.8.8", 53, SocksReply::Echo);
    socks
}

async fn update_proxy(
    client: &Client,
    id: ProxyId,
    patch: ProxyPatch,
    credentials: CredentialsChange,
) {
    client
        .call::<method::ProxyUpdate>(UpdateProxy {
            id,
            patch,
            credentials,
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn new_proxy_settings_reach_a_running_account_at_once() {
    let daemon = RealDaemon::start().await;
    let client = daemon.client().await;
    let proxy = daemon.proxy(&client, "local").await;
    create_instance(&client, "Work", Some(proxy)).await;
    start(&client).await;
    let vm = daemon.last_vm();
    assert!(vm.ask_dns("before.example").await.is_some());
    let asked_before = dns_connects(&daemon.socks);

    let second = second_proxy().await;
    update_proxy(
        &client,
        proxy,
        ProxyPatch {
            port: Some(second.address().port()),
            ..ProxyPatch::default()
        },
        CredentialsChange::Keep,
    )
    .await;
    assert!(vm.ask_dns("after.example").await.is_some());
    assert!(dns_connects(&second) > 0, "the new proxy is used");
    assert_eq!(
        dns_connects(&daemon.socks),
        asked_before,
        "the old proxy is not used any more"
    );
    daemon.stop().await;
}

#[tokio::test]
async fn switching_a_running_account_to_another_proxy_applies_at_once() {
    let daemon = RealDaemon::start().await;
    let client = daemon.client().await;
    let proxy = daemon.proxy(&client, "local").await;
    let view = create_instance(&client, "Work", Some(proxy)).await;
    start(&client).await;
    let vm = daemon.last_vm();

    let second = second_proxy().await;
    let other = client
        .call::<method::ProxyCreate>(NewProxy {
            name: "second".into(),
            host: "127.0.0.1".into(),
            port: second.address().port(),
            credentials: None,
            link: None,
        })
        .await
        .unwrap();
    let asked_before = dns_connects(&daemon.socks);
    client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: view.instance.id,
            patch: InstancePatch {
                proxy_id: Some(other.id),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();
    assert!(vm.ask_dns("switched.example").await.is_some());
    assert!(dns_connects(&second) > 0);
    assert_eq!(dns_connects(&daemon.socks), asked_before);
    assert!(!status(&client).await.pending_restart);

    // A proxy that accounts use cannot be deleted from under them.
    let refused = client
        .call::<method::ProxyDelete>(cm_proto::ProxyTarget { id: other.id })
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::ProxyInUse);
    daemon.stop().await;
}

/// A keychain whose reads fail while `is_broken` is set.
struct FlakySecrets {
    inner: Arc<dyn SecretStore>,
    is_broken: Arc<AtomicBool>,
}

impl SecretStore for FlakySecrets {
    fn proxy_credentials(&self, proxy: ProxyId) -> Result<Option<ProxyCredentials>, SecretError> {
        if self.is_broken.load(Ordering::SeqCst) {
            let unreadable = serde_json::from_str::<()>("").unwrap_err();
            return Err(SecretError::Malformed(unreadable));
        }
        self.inner.proxy_credentials(proxy)
    }

    fn set_proxy_credentials(
        &self,
        proxy: ProxyId,
        credentials: &ProxyCredentials,
    ) -> Result<(), SecretError> {
        self.inner.set_proxy_credentials(proxy, credentials)
    }

    fn delete_proxy_credentials(&self, proxy: ProxyId) -> Result<(), SecretError> {
        self.inner.delete_proxy_credentials(proxy)
    }

    fn check_access(&self) -> Result<(), SecretError> {
        self.inner.check_access()
    }

    fn mcp_secrets(&self, server: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        self.inner.mcp_secrets(server)
    }

    fn set_mcp_secrets(&self, server: &str, value: &[u8]) -> Result<(), SecretError> {
        self.inner.set_mcp_secrets(server, value)
    }

    fn delete_mcp_secrets(&self, server: &str) -> Result<(), SecretError> {
        self.inner.delete_mcp_secrets(server)
    }

    fn session_secret(&self) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        self.inner.session_secret()
    }

    fn set_session_secret(&self, value: &[u8]) -> Result<(), SecretError> {
        self.inner.set_session_secret(value)
    }

    fn delete_session_secret(&self) -> Result<(), SecretError> {
        self.inner.delete_session_secret()
    }
}

#[tokio::test]
async fn an_account_whose_proxy_cannot_be_read_goes_offline_and_says_why() {
    let is_broken = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&is_broken);
    let daemon = RealDaemon::start_with_secrets(move |inner| {
        Arc::new(FlakySecrets {
            inner,
            is_broken: flag,
        })
    })
    .await;
    let client = daemon.client().await;
    let proxy = daemon.proxy(&client, "local").await;
    create_instance(&client, "Work", Some(proxy)).await;
    start(&client).await;
    let vm = daemon.last_vm();

    // New credentials are saved, but cannot be read back: the old settings are not kept.
    is_broken.store(true, Ordering::SeqCst);
    let asked_before = dns_connects(&daemon.socks);
    update_proxy(
        &client,
        proxy,
        ProxyPatch::default(),
        CredentialsChange::Set(ProxyCredentials {
            username: "user".into(),
            password: "secret".into(),
        }),
    )
    .await;
    common::eventually(|| async {
        let status = status(&client).await;
        status
            .last_error
            .is_some_and(|error| error.code == ErrorCode::KeychainFailed)
            && status.proxy_health.is_none()
    })
    .await;
    assert_eq!(status(&client).await.state, InstanceState::Running);
    assert_eq!(vm.ask_dns("offline.example").await, Some(SERVFAIL));
    assert_eq!(
        dns_connects(&daemon.socks),
        asked_before,
        "nothing leaves an account without a usable proxy"
    );

    is_broken.store(false, Ordering::SeqCst);
    update_proxy(
        &client,
        proxy,
        ProxyPatch::default(),
        CredentialsChange::Clear,
    )
    .await;
    common::eventually(|| async { status(&client).await.last_error.is_none() }).await;
    assert!(vm.ask_dns("online.example").await.is_some());
    assert!(dns_connects(&daemon.socks) > asked_before);
    daemon.stop().await;
}
