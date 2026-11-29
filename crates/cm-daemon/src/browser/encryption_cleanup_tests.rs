#![allow(clippy::unwrap_used)]

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use cm_model::{
    BrowserKeyId, Environment, InstanceId, InstanceName, ProxyCredentials, ProxyId, Resources,
};
use cm_platform::{BrowserEncryptionKey, MemoryStore, SecretError};
use cm_store::{NewInstanceRecord, RestoreRecords, Store};
use jiff::Timestamp;
use zeroize::Zeroizing;

use super::*;

#[derive(Default)]
struct Gate {
    open: Mutex<bool>,
    condition: Condvar,
    entered: tokio::sync::Notify,
}

impl Gate {
    fn release(&self) {
        *self.open.lock().unwrap() = true;
        self.condition.notify_all();
    }
}

struct Release(Arc<Gate>);
impl Drop for Release {
    fn drop(&mut self) {
        self.0.release();
    }
}

#[derive(Default)]
struct Secrets {
    inner: MemoryStore,
    fail: AtomicBool,
    fail_only: Option<BrowserKeyId>,
    calls: AtomicUsize,
    gate: Option<Arc<Gate>>,
}

impl SecretStore for Secrets {
    fn browser_key(&self, id: BrowserKeyId) -> Result<Option<BrowserEncryptionKey>, SecretError> {
        self.inner.browser_key(id)
    }
    fn insert_browser_key(
        &self,
        id: BrowserKeyId,
        key: &BrowserEncryptionKey,
    ) -> Result<(), SecretError> {
        self.inner.insert_browser_key(id, key)
    }
    fn delete_browser_key(&self, id: BrowserKeyId) -> Result<(), SecretError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if let Some(gate) = &self.gate {
            gate.entered.notify_one();
            let mut open = gate.open.lock().unwrap();
            while !*open {
                open = gate.condition.wait(open).unwrap();
            }
        }
        if self.fail.load(Ordering::SeqCst) && self.fail_only.is_none_or(|key| key == id) {
            return Err(SecretError::BrowserKeysUnsupported);
        }
        self.inner.delete_browser_key(id)
    }
    fn proxy_credentials(&self, id: ProxyId) -> Result<Option<ProxyCredentials>, SecretError> {
        self.inner.proxy_credentials(id)
    }
    fn set_proxy_credentials(
        &self,
        id: ProxyId,
        value: &ProxyCredentials,
    ) -> Result<(), SecretError> {
        self.inner.set_proxy_credentials(id, value)
    }
    fn delete_proxy_credentials(&self, id: ProxyId) -> Result<(), SecretError> {
        self.inner.delete_proxy_credentials(id)
    }
    fn check_access(&self) -> Result<(), SecretError> {
        self.inner.check_access()
    }
    fn mcp_secrets(&self, id: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        self.inner.mcp_secrets(id)
    }
    fn set_mcp_secrets(&self, id: &str, value: &[u8]) -> Result<(), SecretError> {
        self.inner.set_mcp_secrets(id, value)
    }
    fn delete_mcp_secrets(&self, id: &str) -> Result<(), SecretError> {
        self.inner.delete_mcp_secrets(id)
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

fn queued_store(key_id: BrowserKeyId) -> StoreHandle {
    let mut store = Store::open_in_memory().unwrap();
    queue_account(&mut store, key_id);
    StoreHandle::new(store)
}

fn queue_account(store: &mut Store, key_id: BrowserKeyId) {
    let mut seed = Store::open_in_memory().unwrap();
    let instance = seed
        .create_instance(NewInstanceRecord {
            id: InstanceId::generate(),
            name: InstanceName::parse("Owned key cleanup").unwrap(),
            color: None,
            proxy_id: None,
            environment: Environment {
                timezone: cm_model::Timezone::utc(),
                locale: cm_model::Locale::parse("en_US.UTF-8").unwrap(),
            },
            resources: Resources::DEFAULT,
            hardware: cm_model::HardwareProfile::default(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            created_at: Timestamp::now(),
        })
        .unwrap();
    let mut identity = seed.browser_identity(instance.id).unwrap();
    identity.encryption_version = 1;
    identity.encryption_key_id = Some(key_id);
    let records = RestoreRecords {
        proxies: Vec::new(),
        instances: vec![instance.clone()],
        folders: Vec::new(),
        port_forwards: Vec::new(),
        next_slot: cm_model::Slot::new(2).unwrap(),
        preferences: store.load_preferences().unwrap(),
        restored_at: Timestamp::now(),
    };
    let mut stage = store.stage_restore(&records).unwrap();
    stage
        .restore_browser_identity(instance.id, &identity)
        .unwrap();
    stage.commit().unwrap();
    store.delete_instance(instance.id, false).unwrap();
}

async fn permit() -> Arc<OwnedSemaphorePermit> {
    Arc::new(Arc::new(Semaphore::new(1)).acquire_owned().await.unwrap())
}

async fn one_pass(
    store: StoreHandle,
    secrets: Arc<dyn SecretStore>,
    permit: Arc<OwnedSemaphorePermit>,
) -> Result<usize, ApiError> {
    drain(store, secrets, permit, &mut HashSet::new()).await
}

#[tokio::test]
async fn failed_secret_deletion_stays_queued_and_retry_preserves_other_keys() {
    let key_id = BrowserKeyId::generate();
    let other = BrowserKeyId::generate();
    let store = queued_store(key_id);
    let secrets = Arc::new(Secrets::default());
    let key = BrowserEncryptionKey::from_bytes([61; 32]);
    secrets.insert_browser_key(key_id, &key).unwrap();
    secrets.insert_browser_key(other, &key).unwrap();
    secrets.fail.store(true, Ordering::SeqCst);
    assert_eq!(
        one_pass(store.clone(), secrets.clone(), permit().await)
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        store
            .call(|store| store.pending_browser_key_cleanup())
            .await
            .unwrap(),
        [key_id]
    );
    assert!(secrets.browser_key(key_id).unwrap().is_some());
    secrets.fail.store(false, Ordering::SeqCst);
    assert_eq!(
        one_pass(store.clone(), secrets.clone(), permit().await)
            .await
            .unwrap(),
        1
    );
    assert!(
        store
            .call(|store| store.pending_browser_key_cleanup())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(secrets.browser_key(key_id).unwrap().is_none());
    assert_eq!(
        secrets.browser_key(other).unwrap().unwrap().as_bytes(),
        key.as_bytes()
    );
    assert_eq!(secrets.calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn cancelled_wait_keeps_the_worker_slot_and_database_usable_until_os_returns() {
    let id = BrowserKeyId::generate();
    let store = queued_store(id);
    let gate = Arc::new(Gate::default());
    let _release = Release(gate.clone());
    let secrets = Arc::new(Secrets {
        gate: Some(gate.clone()),
        ..Secrets::default()
    });
    secrets
        .insert_browser_key(id, &BrowserEncryptionKey::from_bytes([39; 32]))
        .unwrap();
    let slots = Arc::new(Semaphore::new(1));
    let owned_permit = Arc::new(slots.clone().acquire_owned().await.unwrap());
    let worker = tokio::spawn(one_pass(store.clone(), secrets.clone(), owned_permit));
    tokio::time::timeout(Duration::from_secs(2), gate.entered.notified())
        .await
        .unwrap();
    tokio::time::timeout(
        Duration::from_secs(2),
        store.call(|store| store.load_preferences()),
    )
    .await
    .unwrap()
    .unwrap();
    worker.abort();
    assert!(worker.await.unwrap_err().is_cancelled());
    assert!(slots.clone().try_acquire_owned().is_err());
    gate.release();
    let _available = tokio::time::timeout(Duration::from_secs(2), slots.acquire_owned())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        store
            .call(|store| store.pending_browser_key_cleanup())
            .await
            .unwrap(),
        [id]
    );
    assert_eq!(
        one_pass(store.clone(), secrets, permit().await)
            .await
            .unwrap(),
        1
    );
    assert!(
        store
            .call(|store| store.pending_browser_key_cleanup())
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn multiple_batches_continue_past_failure_without_retrying_the_failed_key() {
    let failed: BrowserKeyId = "00000000-0000-4000-8000-000000000001".parse().unwrap();
    let secrets = Arc::new(Secrets {
        fail_only: Some(failed),
        ..Secrets::default()
    });
    secrets.fail.store(true, Ordering::SeqCst);
    let mut store = Store::open_in_memory().unwrap();
    let mut ids = vec![failed];
    ids.extend((0..33).map(|_| BrowserKeyId::generate()));
    for id in &ids {
        queue_account(&mut store, *id);
        secrets
            .insert_browser_key(*id, &BrowserEncryptionKey::from_bytes([31; 32]))
            .unwrap();
    }
    let store = StoreHandle::new(store);
    let worker = Arc::new(Worker::new());
    assert_eq!(
        worker
            .start(store.clone(), secrets.clone())
            .unwrap()
            .await
            .unwrap()
            .unwrap(),
        33
    );
    assert_eq!(secrets.calls.load(Ordering::SeqCst), 34);
    assert_eq!(
        store
            .call(|store| store.pending_browser_key_cleanup())
            .await
            .unwrap(),
        [failed]
    );
    secrets.fail.store(false, Ordering::SeqCst);
    assert_eq!(
        worker
            .start(store.clone(), secrets.clone())
            .unwrap()
            .await
            .unwrap()
            .unwrap(),
        1
    );
    assert!(
        store
            .call(|store| store.pending_browser_key_cleanup())
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(secrets.calls.load(Ordering::SeqCst), 35);
}

#[tokio::test]
async fn deletion_during_active_worker_rechecks_even_a_lower_sorting_key() {
    let first: BrowserKeyId = "00000000-0000-4000-8000-000000000002".parse().unwrap();
    let late: BrowserKeyId = "00000000-0000-4000-8000-000000000001".parse().unwrap();
    let store = queued_store(first);
    let worker = Arc::new(Worker::new());
    let gate = Arc::new(Gate::default());
    let _release = Release(gate.clone());
    let secrets = Arc::new(Secrets {
        gate: Some(gate.clone()),
        ..Secrets::default()
    });
    for id in [first, late] {
        secrets
            .insert_browser_key(id, &BrowserEncryptionKey::from_bytes([41; 32]))
            .unwrap();
    }
    let task = worker.start(store.clone(), secrets.clone()).unwrap();
    tokio::time::timeout(Duration::from_secs(2), gate.entered.notified())
        .await
        .unwrap();
    store
        .call(move |store| {
            queue_account(store, late);
            Ok(())
        })
        .await
        .unwrap();
    assert!(worker.start(store.clone(), secrets.clone()).is_none());
    gate.release();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .unwrap()
            .unwrap()
            .unwrap(),
        2
    );
    assert_eq!(secrets.calls.load(Ordering::SeqCst), 2);
    assert!(
        store
            .call(|store| store.pending_browser_key_cleanup())
            .await
            .unwrap()
            .is_empty()
    );
}
