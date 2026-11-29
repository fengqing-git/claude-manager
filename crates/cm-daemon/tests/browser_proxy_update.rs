//! A browser open waits for the complete proxy record and credential update.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use cm_client::Client;
use cm_model::{ProxyCredentials, ProxyId};
use cm_platform::{SecretError, SecretStore};
use cm_proto::method;
use cm_proto::{
    BrowserState, BrowserUnavailableReason, CredentialsChange, InstanceState, OpenBrowser,
    ProxyPatch, UpdateProxy,
};
use common::real::RealDaemon;
use common::{WAIT, create_instance};
use secrecy::ExposeSecret;
use tokio::sync::Notify;
use tokio::time::timeout;
use zeroize::Zeroizing;

#[derive(Default)]
struct WriteGate {
    armed: AtomicBool,
    entered: Notify,
    released: Mutex<bool>,
    wake: Condvar,
}

impl WriteGate {
    fn pause_next(self: &Arc<Self>) -> ReleaseOnDrop {
        *self.released.lock().unwrap() = false;
        self.armed.store(true, Ordering::SeqCst);
        ReleaseOnDrop(Arc::clone(self))
    }

    fn wait_if_armed(&self) {
        if !self.armed.swap(false, Ordering::SeqCst) {
            return;
        }
        let mut released = self.released.lock().unwrap();
        self.entered.notify_one();
        while !*released {
            released = self.wake.wait(released).unwrap();
        }
    }
}

struct ReleaseOnDrop(Arc<WriteGate>);

impl Drop for ReleaseOnDrop {
    fn drop(&mut self) {
        *self
            .0
            .released
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
        self.0.wake.notify_all();
    }
}

struct PausingSecrets {
    inner: Arc<dyn SecretStore>,
    gate: Arc<WriteGate>,
}

impl SecretStore for PausingSecrets {
    fn proxy_credentials(&self, proxy: ProxyId) -> Result<Option<ProxyCredentials>, SecretError> {
        self.inner.proxy_credentials(proxy)
    }

    fn set_proxy_credentials(
        &self,
        proxy: ProxyId,
        credentials: &ProxyCredentials,
    ) -> Result<(), SecretError> {
        self.gate.wait_if_armed();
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_browser_open_waits_for_proxy_record_and_credentials_to_commit() {
    let gate = Arc::new(WriteGate::default());
    let secrets_gate = Arc::clone(&gate);
    let daemon = RealDaemon::start_with_secrets(move |inner| {
        Arc::new(PausingSecrets {
            inner,
            gate: secrets_gate,
        })
    })
    .await;
    let client = daemon.client().await;
    let proxy = daemon.proxy(&client, "Updating proxy").await;
    let old_port = daemon.socks.address().port();
    let new_port = if old_port == u16::MAX {
        old_port - 1
    } else {
        old_port + 1
    };
    let credentials = ProxyCredentials {
        username: "regional-fixture-user".into(),
        password: "regional-fixture-password".into(),
    };
    let release = gate.pause_next();
    let update = client.call::<method::ProxyUpdate>(UpdateProxy {
        id: proxy,
        patch: ProxyPatch {
            host: Some("127.0.0.2".into()),
            port: Some(new_port),
            ..ProxyPatch::default()
        },
        credentials: CredentialsChange::Set(credentials.clone()),
    });
    tokio::pin!(update);
    assert!(futures::poll!(&mut update).is_pending());
    timeout(WAIT, gate.entered.notified()).await.unwrap();

    // Joining after the update's account snapshot avoids its per-account locks masking the global lock.
    let account = create_instance(&client, "Late browser", Some(proxy)).await;
    assert_eq!(account.status.state, InstanceState::Stopped);
    let observer = Client::connect(&daemon.daemon.options()).await.unwrap();
    assert!(!observer.welcome().busy);
    drop(observer);
    let open = client.call::<method::BrowserOpen>(OpenBrowser {
        instance: account.instance.id,
        url: None,
    });
    tokio::pin!(open);
    assert!(futures::poll!(&mut open).is_pending());

    // The welcome bit observes the handler's OpenPermit, not merely bytes queued by the client.
    timeout(WAIT, async {
        loop {
            let observer = Client::connect(&daemon.daemon.options()).await.unwrap();
            if observer.welcome().busy {
                break;
            }
            assert!(
                futures::poll!(&mut open).is_pending(),
                "browser open crossed the paused proxy update"
            );
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the daemon must observe the browser request before the update is released");
    let snapshot = timeout(WAIT, client.call::<method::SystemSnapshot>(()))
        .await
        .unwrap()
        .unwrap();
    let before = snapshot
        .proxies
        .iter()
        .find(|item| item.id == proxy)
        .unwrap();
    assert_eq!(before.host.to_string(), "127.0.0.1");
    assert_eq!(before.port.get(), old_port);
    assert!(!before.has_credentials);
    assert!(
        daemon
            .daemon
            .secrets
            .proxy_credentials(proxy)
            .unwrap()
            .is_none()
    );
    assert!(!*gate.released.lock().unwrap());
    assert!(futures::poll!(&mut update).is_pending());
    assert!(futures::poll!(&mut open).is_pending());

    drop(release);
    let updated = timeout(WAIT, update).await.unwrap().unwrap();
    let opened = timeout(WAIT, open).await.unwrap().unwrap();
    assert_eq!(opened.state, BrowserState::Blocked);
    assert!(matches!(
        opened.unavailable,
        Some(
            BrowserUnavailableReason::CoreMissing
                | BrowserUnavailableReason::IsolationUnavailable
                | BrowserUnavailableReason::UnsupportedPlatform
        )
    ));
    let snapshot = client.call::<method::SystemSnapshot>(()).await.unwrap();
    let stored = snapshot
        .proxies
        .iter()
        .find(|item| item.id == proxy)
        .unwrap();
    assert_eq!(stored.id, updated.id);
    assert_eq!(stored.name, updated.name);
    assert_eq!(stored.created_at, updated.created_at);
    assert_eq!(
        stored.updated_at.as_millisecond(),
        updated.updated_at.as_millisecond()
    );
    assert_eq!(stored.host.to_string(), "127.0.0.2");
    assert_eq!(stored.port.get(), new_port);
    assert!(stored.has_credentials);
    let stored_credentials = daemon
        .daemon
        .secrets
        .proxy_credentials(proxy)
        .unwrap()
        .unwrap();
    assert_eq!(stored_credentials.username, credentials.username);
    assert!(stored_credentials.password.expose_secret() == credentials.password.expose_secret());
    assert_eq!(daemon.hypervisor.launches(), 0);
    assert!(daemon.socks.connects().is_empty());
    daemon.stop().await;
}
