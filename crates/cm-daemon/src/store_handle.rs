use std::sync::{Arc, Mutex, PoisonError};

use cm_proto::ApiError;
use cm_store::{Store, StoreError};

use crate::errors::api;

/// The one database connection, used from blocking tasks.
#[derive(Debug, Clone)]
pub(crate) struct StoreHandle {
    store: Arc<Mutex<Store>>,
}

impl StoreHandle {
    pub(crate) fn new(store: Store) -> Self {
        Self {
            store: Arc::new(Mutex::new(store)),
        }
    }

    /// Runs `operation` on a blocking thread.
    pub(crate) async fn call<T, F>(&self, operation: F) -> Result<T, ApiError>
    where
        F: FnOnce(&mut Store) -> Result<T, StoreError> + Send + 'static,
        T: Send + 'static,
    {
        let store = Arc::clone(&self.store);
        tokio::task::spawn_blocking(move || {
            // A panic mid-operation rolls back its transaction, so the store stays usable.
            let mut store = store.lock().unwrap_or_else(PoisonError::into_inner);
            operation(&mut store)
        })
        .await
        .map_err(api)?
        .map_err(api)
    }
}
