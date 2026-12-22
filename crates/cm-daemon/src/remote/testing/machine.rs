//! A computer in memory for the remote methods' tests: one account, `Work`, with two folders.

use std::sync::{Mutex, PoisonError};

use async_trait::async_trait;
use cm_chat_proto::{InstanceId, ModelChoice, PermissionModeId};
use cm_proto::ApiError;
use cm_remote::api::{Account, AccountOptions, AccountState, ComputerEvent};
use tokio::sync::broadcast;

use super::chats::account;
use crate::remote::api::{Machine, OfferedFolder};

/// One account, `Work`, with two folders.
pub(crate) struct FakeMachine {
    changes: broadcast::Sender<ComputerEvent>,
    started: Mutex<u32>,
    default_mode: Mutex<Option<PermissionModeId>>,
    /// Where the folder `f-app` is on this computer, when a test made it.
    app_path: Mutex<Option<String>>,
}

impl Default for FakeMachine {
    fn default() -> Self {
        Self {
            changes: broadcast::channel(16).0,
            started: Mutex::new(0),
            default_mode: Mutex::new(None),
            app_path: Mutex::new(None),
        }
    }
}

impl FakeMachine {
    /// The mode the account's new conversations start in when they name none.
    pub(crate) fn set_default_mode(&self, mode: Option<PermissionModeId>) {
        *self
            .default_mode
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = mode;
    }

    /// The folder `f-app` is `path` on this computer from now on.
    pub(crate) fn put_app_at(&self, path: &str) {
        *self.app_path.lock().unwrap_or_else(PoisonError::into_inner) = Some(path.to_owned());
    }

    pub(crate) fn starts(&self) -> u32 {
        *self.started.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn tell(&self, event: ComputerEvent) {
        let _ = self.changes.send(event);
    }
}

fn work(state: AccountState) -> Account {
    Account {
        id: account(),
        name: "Work".to_owned(),
        color_index: 2,
        state,
        is_startable: true,
        avatar: None,
        chat_start_blocked: None,
    }
}

#[async_trait]
impl Machine for FakeMachine {
    fn name(&self) -> String {
        "Studio".to_owned()
    }

    async fn accounts(&self) -> Result<Vec<Account>, ApiError> {
        Ok(vec![work(AccountState::Running)])
    }

    fn account_name(&self, account: InstanceId) -> Option<String> {
        (account == super::chats::account()).then(|| "Work".to_owned())
    }

    fn has_account(&self, account: InstanceId) -> Option<bool> {
        Some(account == super::chats::account())
    }

    async fn start_account(&self, account: InstanceId) -> Result<Account, ApiError> {
        if account != super::chats::account() {
            return Err(ApiError::not_found("account", "?"));
        }
        *self.started.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        Ok(work(AccountState::Starting { percent: None }))
    }

    async fn folders(&self, _account: InstanceId) -> Result<Vec<OfferedFolder>, ApiError> {
        Ok(vec![
            OfferedFolder {
                id: "f-app".to_owned(),
                name: "app".to_owned(),
                location: "~/Developer/app".to_owned(),
                is_read_only: false,
                path: self
                    .app_path
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone()
                    .unwrap_or_else(|| "/Users/me/Developer/app".to_owned()),
                is_account_folder: false,
            },
            OfferedFolder {
                id: "f-docs".to_owned(),
                name: "docs".to_owned(),
                location: "~/docs".to_owned(),
                is_read_only: true,
                path: "/Users/me/docs".to_owned(),
                is_account_folder: false,
            },
        ])
    }

    fn options(&self, _account: InstanceId) -> AccountOptions {
        let mut options = crate::remote::api::options::cli_modes();
        options.mode = *self
            .default_mode
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        options.models = ["sonnet", "opus"]
            .into_iter()
            .map(|id| ModelChoice {
                id: id.to_owned(),
                label: id.to_owned(),
                ..ModelChoice::default()
            })
            .collect();
        options
    }

    async fn avatar(
        &self,
        account: InstanceId,
    ) -> Result<Option<crate::avatar::phone::Small>, ApiError> {
        if account != super::chats::account() {
            return Err(ApiError::not_found("account", "?"));
        }
        Ok(None)
    }

    fn changes(&self) -> broadcast::Receiver<ComputerEvent> {
        self.changes.subscribe()
    }
}
