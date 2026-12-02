//! Sign-ins made for Claude Desktop's account in Claude Code's own place whose result nobody has
//! verified yet (`docs/engines.md`〈授權〉): until then they are not Claude Code's, over the
//! daemon's restarts too.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cm_model::InstanceId;
use cm_proto::ApiError;
use tokio::time::Instant;

use crate::store_handle::StoreHandle;

/// One that could not be verified is tried again this much later.
const AGAIN: std::time::Duration = std::time::Duration::from_secs(5);

#[derive(Debug, Clone)]
struct Left {
    /// Whom it is to be.
    email: String,
    /// The authorization that made it still runs, and verifies it.
    is_running: bool,
    again: Option<Instant>,
}

#[derive(Default)]
pub(crate) struct Unverified {
    store: Option<StoreHandle>,
    accounts: Mutex<HashMap<InstanceId, Left>>,
}

impl Unverified {
    /// With what an earlier daemon left.
    pub(crate) fn new(store: StoreHandle, left: HashMap<InstanceId, String>) -> Arc<Self> {
        let accounts = left
            .into_iter()
            .map(|(account, email)| {
                let left = Left {
                    email,
                    is_running: false,
                    again: None,
                };
                (account, left)
            })
            .collect();
        Arc::new(Self {
            store: Some(store),
            accounts: Mutex::new(accounts),
        })
    }

    /// Before Claude Code may sign in: kept first, so that nothing is ever used unverified.
    pub(crate) async fn begin(&self, account: InstanceId, email: &str) -> Result<(), ApiError> {
        self.save(account, Some(email.to_owned())).await?;
        self.lock().insert(
            account,
            Left {
                email: email.to_owned(),
                is_running: true,
                again: None,
            },
        );
        Ok(())
    }

    /// The authorization is over; what it left unverified is verified before its next use.
    pub(crate) fn ended(&self, account: InstanceId) {
        if let Some(left) = self.lock().get_mut(&account) {
            left.is_running = false;
        }
    }

    pub(crate) async fn verified(&self, account: InstanceId) {
        self.lock().remove(&account);
        if let Err(error) = self.save(account, None).await {
            tracing::warn!(instance = %account, code = %error.code, "a verified sign-in is verified again after the next start");
        }
    }

    /// Whom Claude Code's own sign-in is to be verified as, while it is not.
    pub(crate) fn expected(&self, account: InstanceId) -> Option<String> {
        self.lock().get(&account).map(|left| left.email.clone())
    }

    /// The one to verify now: no authorization does, and a failed try was a while ago.
    pub(crate) fn take_left(&self, account: InstanceId) -> Option<String> {
        let mut accounts = self.lock();
        let left = accounts.get_mut(&account)?;
        let now = Instant::now();
        if left.is_running || left.again.is_some_and(|again| now < again) {
            return None;
        }
        left.again = Some(now + AGAIN);
        Some(left.email.clone())
    }

    async fn save(&self, account: InstanceId, email: Option<String>) -> Result<(), ApiError> {
        let Some(store) = &self.store else {
            return Ok(());
        };
        store
            .call(move |store| store.save_unverified_engine(account, email.as_deref()))
            .await
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<InstanceId, Left>> {
        self.accounts.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
