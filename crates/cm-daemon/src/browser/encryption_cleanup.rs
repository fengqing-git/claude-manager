use std::collections::HashSet;
use std::sync::{Arc, LazyLock, Mutex};

use cm_model::BrowserKeyId;
use cm_platform::SecretStore;
use cm_proto::ApiError;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::errors::api;
use crate::store_handle::StoreHandle;

static WORKER: LazyLock<Arc<Worker>> = LazyLock::new(|| Arc::new(Worker::new()));

struct Worker {
    slots: Arc<Semaphore>,
    dirty: Mutex<bool>,
}

impl Worker {
    fn new() -> Self {
        Self {
            slots: Arc::new(Semaphore::new(1)),
            dirty: Mutex::new(false),
        }
    }

    fn start(
        self: &Arc<Self>,
        store: StoreHandle,
        secrets: Arc<dyn SecretStore>,
    ) -> Option<tokio::task::JoinHandle<Result<usize, ApiError>>> {
        let mut dirty = self
            .dirty
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *dirty = true;
        let permit = Arc::clone(&self.slots).try_acquire_owned().ok()?;
        *dirty = false;
        let worker = Arc::clone(self);
        Some(tokio::spawn(async move {
            let result = worker.run(store, secrets, Arc::new(permit)).await;
            if let Err(error) = &result {
                tracing::warn!(code = %error.code, "browser key cleanup remains queued");
            }
            result
        }))
    }

    async fn run(
        &self,
        store: StoreHandle,
        secrets: Arc<dyn SecretStore>,
        permit: Arc<OwnedSemaphorePermit>,
    ) -> Result<usize, ApiError> {
        let mut failed = HashSet::new();
        let mut removed = 0;
        loop {
            let result = drain(
                store.clone(),
                Arc::clone(&secrets),
                Arc::clone(&permit),
                &mut failed,
            )
            .await;
            let mut dirty = self
                .dirty
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Ok(count) = result {
                removed += count;
                if *dirty {
                    *dirty = false;
                    drop(dirty);
                    continue;
                }
            }
            *dirty = false;
            // Scheduling and slot release share this lock, so no wakeup can be lost at exit.
            drop(permit);
            return result.map(|_| removed);
        }
    }
}

pub(super) fn schedule(store: StoreHandle, secrets: Arc<dyn SecretStore>) {
    let _task = WORKER.start(store, secrets);
}

async fn drain(
    store: StoreHandle,
    secrets: Arc<dyn SecretStore>,
    permit: Arc<OwnedSemaphorePermit>,
    failed: &mut HashSet<BrowserKeyId>,
) -> Result<usize, ApiError> {
    let mut removed = 0;
    let mut cursor = None;
    loop {
        let keys = store
            .call(move |store| store.pending_browser_key_cleanup_after(cursor))
            .await?;
        if keys.is_empty() {
            return Ok(removed);
        }
        for id in keys {
            cursor = Some(id);
            if failed.contains(&id) {
                continue;
            }
            let secrets = Arc::clone(&secrets);
            let running = Arc::clone(&permit);
            let result = tokio::task::spawn_blocking(move || {
                // The OS call may outlive an aborted async task; it still owns the slot.
                let _running = running;
                secrets.delete_browser_key(id)
            })
            .await
            .map_err(api)?;
            if let Err(error) = result {
                failed.insert(id);
                tracing::warn!(%id, %error, "browser key deletion remains queued");
                continue;
            }
            if store
                .call(move |store| store.complete_browser_key_cleanup(id))
                .await?
            {
                removed += 1;
            }
        }
    }
}

#[cfg(test)]
#[path = "encryption_cleanup_tests.rs"]
mod tests;
