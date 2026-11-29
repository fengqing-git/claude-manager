//! Keychain reads for manual servers' values (and SSH servers' secrets). A read that never returns (a pending keychain
//! prompt, a stuck security service) must not hold up every MCP connection: callers stop
//! waiting after [`READ_LIMIT`], and while that read is still out, later callers wait on it
//! instead of starting another one.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_platform::{SecretError, SecretStore};
use tokio::sync::watch;
use zeroize::Zeroizing;

use crate::errors::Chain;

/// How long one caller waits for the keychain; the read itself carries on.
const READ_LIMIT: Duration = Duration::from_secs(8);

pub(crate) type Outcome = Result<Option<Zeroizing<Vec<u8>>>, String>;
type Pending = watch::Receiver<Option<Arc<Outcome>>>;
type Reading = Arc<Mutex<HashMap<String, Pending>>>;
/// Which kind of item a [`SecretReads`] reads.
type Reader = fn(&dyn SecretStore, &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError>;

pub(crate) struct SecretReads {
    secrets: Arc<dyn SecretStore>,
    reader: Reader,
    reading: Reading,
}

impl SecretReads {
    /// Reads MCP servers' values.
    pub(super) fn new(secrets: Arc<dyn SecretStore>) -> Self {
        Self::with_reader(secrets, |secrets, server| secrets.mcp_secrets(server))
    }

    pub(crate) fn with_reader(secrets: Arc<dyn SecretStore>, reader: Reader) -> Self {
        Self {
            secrets,
            reader,
            reading: Arc::default(),
        }
    }

    /// The values stored for `server`, `Ok(None)` when there are none.
    pub(crate) async fn read(&self, server: &str) -> Outcome {
        self.read_within(server, READ_LIMIT).await
    }

    async fn read_within(&self, server: &str, limit: Duration) -> Outcome {
        let mut pending = self.start(server);
        match tokio::time::timeout(limit, pending.wait_for(Option::is_some)).await {
            Ok(Ok(outcome)) => outcome
                .as_deref()
                .cloned()
                .unwrap_or_else(|| Err("the keychain read ended without an answer".into())),
            Ok(Err(_)) => Err("the keychain read ended without an answer".into()),
            Err(_) => Err("the keychain did not answer in time".into()),
        }
    }

    fn start(&self, server: &str) -> Pending {
        let mut reading = lock(&self.reading);
        if let Some(pending) = reading.get(server) {
            return pending.clone();
        }
        let (answer, pending) = watch::channel(None);
        reading.insert(server.to_owned(), pending.clone());
        drop(reading);
        let secrets = Arc::clone(&self.secrets);
        let reader = self.reader;
        let finished = Finished {
            reading: Arc::clone(&self.reading),
            server: server.to_owned(),
        };
        tokio::task::spawn_blocking(move || {
            let outcome = reader(secrets.as_ref(), &finished.server)
                .map_err(|error| Chain(&error).to_string());
            drop(finished);
            let _ = answer.send(Some(Arc::new(outcome)));
        });
        pending
    }
}

/// Lets the next caller read again once this read is over, however it ended.
struct Finished {
    reading: Reading,
    server: String,
}

impl Drop for Finished {
    fn drop(&mut self) {
        lock(&self.reading).remove(&self.server);
    }
}

fn lock(reading: &Reading) -> MutexGuard<'_, HashMap<String, Pending>> {
    reading.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Condvar, Mutex};

    use cm_platform::{MemoryStore, SecretError};

    use super::*;

    /// Reads that wait until released, counted.
    #[derive(Default)]
    struct Held {
        values: MemoryStore,
        held: Mutex<bool>,
        released: Condvar,
        reads: AtomicUsize,
    }

    impl Held {
        fn hold(&self, held: bool) {
            *self.held.lock().unwrap() = held;
            self.released.notify_all();
        }
    }

    impl SecretStore for Held {
        fn proxy_credentials(
            &self,
            proxy: cm_model::ProxyId,
        ) -> Result<Option<cm_model::ProxyCredentials>, SecretError> {
            self.values.proxy_credentials(proxy)
        }
        fn set_proxy_credentials(
            &self,
            proxy: cm_model::ProxyId,
            credentials: &cm_model::ProxyCredentials,
        ) -> Result<(), SecretError> {
            self.values.set_proxy_credentials(proxy, credentials)
        }
        fn delete_proxy_credentials(&self, proxy: cm_model::ProxyId) -> Result<(), SecretError> {
            self.values.delete_proxy_credentials(proxy)
        }
        fn check_access(&self) -> Result<(), SecretError> {
            self.values.check_access()
        }
        fn mcp_secrets(&self, server: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            let mut held = self.held.lock().unwrap();
            while *held {
                held = self.released.wait(held).unwrap();
            }
            drop(held);
            self.values.mcp_secrets(server)
        }
        fn set_mcp_secrets(&self, server: &str, value: &[u8]) -> Result<(), SecretError> {
            self.values.set_mcp_secrets(server, value)
        }
        fn delete_mcp_secrets(&self, server: &str) -> Result<(), SecretError> {
            self.values.delete_mcp_secrets(server)
        }
        fn session_secret(&self) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
            self.values.session_secret()
        }
        fn set_session_secret(&self, value: &[u8]) -> Result<(), SecretError> {
            self.values.set_session_secret(value)
        }
        fn delete_session_secret(&self) -> Result<(), SecretError> {
            self.values.delete_session_secret()
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_stuck_read_times_out_is_shared_and_is_retried_once_it_ends() {
        let store = Arc::new(Held::default());
        store.set_mcp_secrets("manual:a", b"value").unwrap();
        let reads = SecretReads::new(store.clone());

        assert_eq!(
            reads
                .read("manual:a")
                .await
                .unwrap()
                .as_deref()
                .map(Vec::as_slice),
            Some(&b"value"[..])
        );
        assert_eq!(reads.read("manual:none").await.unwrap(), None);
        assert_eq!(store.reads.load(Ordering::SeqCst), 2);

        store.hold(true);
        let short = Duration::from_millis(200);
        for _ in 0..5 {
            let error = reads.read_within("manual:a", short).await.unwrap_err();
            assert!(error.contains("did not answer in time"), "{error}");
        }
        // Every caller waited on the one read that is still out.
        assert_eq!(store.reads.load(Ordering::SeqCst), 3);

        store.hold(false);
        tokio::time::timeout(Duration::from_secs(5), async {
            while !lock(&reads.reading).is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert!(reads.read("manual:a").await.unwrap().is_some());
        assert_eq!(store.reads.load(Ordering::SeqCst), 4);
    }
}
