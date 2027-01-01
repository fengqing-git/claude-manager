//! What goes on for one account's agy while the account can run.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use cm_instance::{AgyInstall, AgyOutput};
use cm_model::InstanceId;
use cm_proto::{ApiError, InstanceState};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::Accounts;
use super::known::Known;
use super::seen::{self, Seen};
use super::sign_in::Attempt;
use super::switched_off::suspension;
use super::turns::Turns;
use crate::daemon::Daemon;
use crate::instance::InstanceHandle;
use crate::providers::accounts::{ProviderAccounts as _, ProviderNews};
use crate::runtime::Account;

pub(super) struct Line {
    pub(super) id: InstanceId,
    pub(super) handle: InstanceHandle,
    pub(super) account: Account,
    /// Weak: what goes on here must not keep a daemon that stops.
    daemon: Weak<Daemon>,
    pub(super) shutdown: CancellationToken,
    /// What the database has. Whoever saves writes what is known by then.
    saved: Arc<tokio::sync::Mutex<Seen>>,
    /// Held by whoever reads or changes who is signed in, so that whoever did so last has the
    /// last word; when the last whole look began.
    pub(super) looked: tokio::sync::Mutex<Option<Instant>>,
    /// The same of the quota, with which `Known::sign_ins` it was of, and whether it is to be
    /// read soon.
    pub(super) quota_read: tokio::sync::Mutex<Option<(Instant, u64)>>,
    pub(super) is_quota_due: AtomicBool,
    pub(super) attempt: Mutex<Option<Attempt>>,
    /// Whoever signs in or out waits here until the one before is done or given up.
    pub(super) turns: Turns,
}

impl Line {
    /// Of the account whose database row has `saved`.
    pub(super) fn new(
        id: InstanceId,
        handle: InstanceHandle,
        account: Account,
        daemon: &Arc<Daemon>,
        saved: Arc<tokio::sync::Mutex<Seen>>,
    ) -> Self {
        Self {
            id,
            handle,
            account,
            daemon: Arc::downgrade(daemon),
            shutdown: daemon.shutdown.clone(),
            saved,
            looked: tokio::sync::Mutex::default(),
            quota_read: tokio::sync::Mutex::default(),
            is_quota_due: AtomicBool::new(false),
            attempt: Mutex::default(),
            turns: Turns::default(),
        }
    }

    /// For a moment only: never while waiting for anything in Linux.
    pub(super) fn daemon(&self) -> Result<Arc<Daemon>, ApiError> {
        let daemon = self.daemon.upgrade();
        daemon.ok_or_else(|| ApiError::internal("the daemon is stopping"))
    }

    pub(super) fn accounts(&self) -> Result<Arc<Accounts>, ApiError> {
        Ok(Arc::clone(&self.daemon()?.agy))
    }

    pub(super) fn is_running(&self) -> bool {
        self.handle
            .with_status(|status| status.state == InstanceState::Running)
    }

    /// Once Linux does not run any more.
    pub(super) async fn stopped(&self) {
        let mut status = self.handle.watch_status();
        // An account that is gone runs no more either.
        let _ = status
            .wait_for(|status| status.state != InstanceState::Running)
            .await;
    }

    pub(super) fn is_installed(&self) -> bool {
        matches!(
            *self.account.agy_install().borrow(),
            AgyInstall::Ready { .. }
        )
    }

    pub(super) fn known(&self) -> Option<Known> {
        self.accounts().ok()?.known(self.id)
    }

    /// Changes what is known of the account's agy, shows it and keeps it for later. `None` when
    /// the account has none any more.
    pub(super) async fn learn<T>(&self, change: impl FnOnce(&mut Known) -> T) -> Option<T> {
        let learned = self.accounts().ok()?.change(self, change);
        self.save().await;
        learned
    }

    /// One run of agy, for what it says. That Google switched somebody off is told to this, too.
    pub(super) async fn ask_agy(
        &self,
        args: &[&str],
        limit: Duration,
    ) -> Result<AgyOutput, ApiError> {
        let of = self.known().map(|known| known.sign_ins);
        let output = self.account.run_agy(args, limit).await?;
        if output.code != Some(0)
            && let Some(problem) = suspension(&output.stderr)
            && self.known().map(|known| known.sign_ins) == of
        {
            self.accounts()?
                .heard(self.id, ProviderNews::Problem(problem));
        }
        Ok(output)
    }

    /// Whoever is last writes what is known by then, so nothing older ever replaces it.
    pub(super) async fn save(&self) {
        let mut saved = self.saved.lock().await;
        let Ok(daemon) = self.daemon() else {
            return;
        };
        let Some(now) = daemon.agy.known(self.id).map(|known| known.seen) else {
            return;
        };
        let store = daemon.store.clone();
        drop(daemon);
        seen::save(&store, self.id, &saved, &now).await;
        *saved = now;
    }
}
