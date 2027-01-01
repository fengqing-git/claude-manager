use std::sync::{Arc, Mutex, PoisonError};

use cm_proto::ApiError;
use cm_store::{Store, StoreError};

use crate::conversations::Links;
use crate::errors::api;

/// The one database connection, used from blocking tasks.
#[derive(Debug, Clone)]
pub(crate) struct StoreHandle {
    store: Arc<Mutex<Store>>,
    links: Arc<Links>,
}

impl StoreHandle {
    pub(crate) fn new(mut store: Store) -> Self {
        let links = Links::new();
        links.keep_up(&mut store);
        Self {
            store: Arc::new(Mutex::new(store)),
            links: Arc::new(links),
        }
    }

    /// Who is whose sub-session, for those who can't wait for the store.
    pub(crate) fn links(&self) -> &Links {
        &self.links
    }

    /// Runs `operation` on a blocking thread.
    pub(crate) async fn call<T, F>(&self, operation: F) -> Result<T, ApiError>
    where
        F: FnOnce(&mut Store) -> Result<T, StoreError> + Send + 'static,
        T: Send + 'static,
    {
        let (store, links) = (Arc::clone(&self.store), Arc::clone(&self.links));
        tokio::task::spawn_blocking(move || {
            // A panic mid-operation rolls back its transaction, so the store stays usable.
            let mut store = store.lock().unwrap_or_else(PoisonError::into_inner);
            let result = operation(&mut store);
            links.keep_up(&mut store);
            result
        })
        .await
        .map_err(api)?
        .map_err(api)
    }
}
