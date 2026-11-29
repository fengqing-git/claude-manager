//! [`Machine`] over the daemon: accounts from `instance.list`, kept up to date from its events
//! and from the engine switch, folders from `folder.list`, what new conversations start with
//! from the chat service, and pictures from the accounts' folders.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError, Weak};

use async_trait::async_trait;
use cm_chat_proto::{InstanceId, ModelChoice, PermissionModeId};
use cm_model::{ChatEngine, ChatEngineReason};
use cm_proto::{ApiError, Event, FolderState, InstanceState, InstanceView, StartInstance};
use cm_remote::api::{Account, AccountOptions, AccountState, ChatStartBlock, ComputerEvent};
use tokio::sync::broadcast;

use super::super::model_names::{display_name, named};
use super::{Machine, OfferedFolder};
use crate::avatar::phone::Small;
use crate::daemon::Daemon;

/// The launch option that starts the account's conversations in full access when they name no
/// mode (`claude_launch/catalog.rs`).
const SKIP_PERMISSIONS: &str = "skip-permissions";

pub(crate) struct DaemonMachine {
    name: String,
    daemon: OnceLock<Weak<Daemon>>,
    known: Mutex<Option<Vec<Account>>>,
    /// Accounts whose conversations start in full access when they name no mode.
    skip_permissions: Mutex<HashSet<InstanceId>>,
    /// The newest picture made small for each account.
    avatars: Mutex<HashMap<InstanceId, Small>>,
    changes: broadcast::Sender<ComputerEvent>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Plain values; whole after any panic.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl DaemonMachine {
    pub(crate) fn new(name: String) -> Self {
        Self {
            name,
            daemon: OnceLock::new(),
            known: Mutex::new(None),
            skip_permissions: Mutex::default(),
            avatars: Mutex::default(),
            changes: broadcast::channel(64).0,
        }
    }

    /// Called once the daemon exists; follows its accounts, conversation lists and engine.
    pub(crate) fn bind(self: &std::sync::Arc<Self>, daemon: &std::sync::Arc<Daemon>) {
        let _ = self.daemon.set(std::sync::Arc::downgrade(daemon));
        let mut events = daemon.events.subscribe();
        let this = std::sync::Arc::downgrade(self);
        let shutdown = daemon.shutdown.clone();
        tokio::spawn(async move {
            loop {
                let event = tokio::select! {
                    () = shutdown.cancelled() => return,
                    event = events.recv() => event,
                };
                let Some(this) = this.upgrade() else {
                    return;
                };
                match event {
                    Ok(Event::InstanceStatus(change)) => this.status_changed(&change),
                    Ok(Event::InstanceChanged(view)) => this.instance_changed(&view),
                    Ok(Event::InstanceRemoved(removed)) => this.removed(removed.id),
                    Ok(Event::ConversationIndexChanged(_)) => {
                        let _ = this.changes.send(ComputerEvent::RecentChanged);
                    }
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
        });
        let (mut preferences, mut server) = daemon.chat.surroundings.switch.changes();
        let this = std::sync::Arc::downgrade(self);
        let shutdown = daemon.shutdown.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = shutdown.cancelled() => return,
                    changed = preferences.changed() => if changed.is_err() { return },
                    changed = server.changed() => if changed.is_err() { return },
                }
                let Some(this) = this.upgrade() else {
                    return;
                };
                this.engine_changed();
            }
        });
    }

    fn daemon(&self) -> Result<std::sync::Arc<Daemon>, ApiError> {
        self.daemon
            .get()
            .and_then(Weak::upgrade)
            .ok_or_else(|| ApiError::internal("the daemon is stopping"))
    }

    /// Applies `change` to the account it is about, if it was read, and tells the phones.
    fn change(&self, id: InstanceId, change: impl FnOnce(&mut Account)) {
        let account = {
            let mut known = locked(&self.known);
            let Some(account) = known
                .as_mut()
                .and_then(|accounts| accounts.iter_mut().find(|account| account.id == id))
            else {
                return;
            };
            let before = account.clone();
            change(account);
            if *account == before {
                return;
            }
            account.clone()
        };
        let _ = self.changes.send(ComputerEvent::AccountChanged { account });
    }

    fn status_changed(&self, change: &cm_proto::StatusChanged) {
        let id = InstanceId::from(change.instance.as_uuid());
        self.change(id, |account| account.state = state_of(&change.status.state));
    }

    /// Renamed, recoloured, a new picture, or a new account.
    fn instance_changed(&self, view: &InstanceView) {
        let Ok(daemon) = self.daemon() else {
            return;
        };
        let now = account_of(&daemon, view);
        self.note_launch(view);
        let is_new = {
            let mut known = locked(&self.known);
            match known.as_mut() {
                None => return,
                Some(accounts) if accounts.iter().any(|account| account.id == now.id) => false,
                Some(accounts) => {
                    accounts.push(now.clone());
                    true
                }
            }
        };
        if is_new {
            let _ = self
                .changes
                .send(ComputerEvent::AccountChanged { account: now });
        } else {
            self.change(now.id, |account| *account = now.clone());
        }
    }

    fn removed(&self, id: cm_model::InstanceId) {
        let id = InstanceId::from(id.as_uuid());
        let was_known = locked(&self.known).as_mut().is_some_and(|accounts| {
            let before = accounts.len();
            accounts.retain(|account| account.id != id);
            accounts.len() != before
        });
        locked(&self.avatars).remove(&id);
        if was_known {
            let _ = self
                .changes
                .send(ComputerEvent::AccountRemoved { account: id });
        }
    }

    /// The engine switch moved: every account says so to the phones that follow it.
    fn engine_changed(&self) {
        let Ok(daemon) = self.daemon() else {
            return;
        };
        let blocked = chat_start_blocked(&daemon);
        let ids: Vec<InstanceId> = locked(&self.known)
            .as_ref()
            .map(|accounts| accounts.iter().map(|account| account.id).collect())
            .unwrap_or_default();
        for id in ids {
            self.change(id, |account| account.chat_start_blocked = blocked);
        }
    }

    fn note_launch(&self, view: &InstanceView) {
        let id = InstanceId::from(view.instance.id.as_uuid());
        let skips = view
            .instance
            .claude_options
            .iter()
            .any(|option| option == SKIP_PERMISSIONS);
        let mut skipping = locked(&self.skip_permissions);
        if skips {
            skipping.insert(id);
        } else {
            skipping.remove(&id);
        }
    }
}

fn state_of(state: &InstanceState) -> AccountState {
    match state {
        InstanceState::Running => AccountState::Running,
        InstanceState::Stopping | InstanceState::Deleting => AccountState::Stopping,
        InstanceState::Stopped => AccountState::Stopped,
        InstanceState::Starting { .. } => AccountState::Starting { percent: None },
        InstanceState::Failed { .. } => AccountState::Failed {
            code: "startFailed".to_owned(),
        },
    }
}

/// Why a phone's conversations cannot start or go on now: they run on the daemon's engine only.
/// The accounts overview says the same of each account.
pub(crate) fn chat_start_blocked(daemon: &Daemon) -> Option<ChatStartBlock> {
    let (choice, _) = daemon.chat.surroundings.switch.choice();
    match (choice.engine, choice.reason) {
        (ChatEngine::Daemon, _) => None,
        (ChatEngine::App, ChatEngineReason::Server) => Some(ChatStartBlock::EnginePaused),
        (ChatEngine::App, ChatEngineReason::Preference | ChatEngineReason::Build) => {
            Some(ChatStartBlock::EngineOff)
        }
    }
}

fn account_of(daemon: &Daemon, view: &InstanceView) -> Account {
    Account {
        id: InstanceId::from(view.instance.id.as_uuid()),
        name: cm_remote::fit_text(view.instance.name.as_str(), cm_remote::MAX_NAME_LEN),
        color_index: cm_model::Color::ALL
            .iter()
            .position(|color| *color == view.instance.color)
            .and_then(|index| u8::try_from(index).ok())
            .unwrap_or(0),
        state: state_of(&view.status.state),
        is_startable: daemon.auth.permit(&view.instance).is_ok(),
        avatar: view.instance.avatar.clone(),
        chat_start_blocked: chat_start_blocked(daemon),
    }
}

/// What a new conversation of the account starts with, from what its conversations reported.
/// The default mode is the one the person's newest conversation tab started in; otherwise full
/// access where the account starts its conversations so, otherwise not known.
fn options_from(
    seen: crate::chat::known_controls::AccountSeen,
    skips_permissions: bool,
) -> AccountOptions {
    let mut options = super::super::options::cli_modes();
    options.models = seen.models.into_iter().map(named).collect();
    if let Some(model) = &seen.default_model
        && !options.models.iter().any(|choice| choice.id == *model)
        && let Some(label) = display_name(model)
    {
        options.models.push(ModelChoice {
            id: model.clone(),
            label,
            description: None,
        });
    }
    options.model = seen.default_model;
    options.mode = seen
        .desktop_mode
        .or(skips_permissions.then_some(PermissionModeId::Bypass));
    options
}

#[async_trait]
impl Machine for DaemonMachine {
    fn name(&self) -> String {
        self.name.clone()
    }

    async fn accounts(&self) -> Result<Vec<Account>, ApiError> {
        let daemon = self.daemon()?;
        let views = crate::views::instance_views(&daemon).await?;
        for view in &views {
            self.note_launch(view);
        }
        let accounts: Vec<Account> = views.iter().map(|view| account_of(&daemon, view)).collect();
        *locked(&self.known) = Some(accounts.clone());
        Ok(accounts)
    }

    fn account_name(&self, account: InstanceId) -> Option<String> {
        locked(&self.known)
            .as_ref()?
            .iter()
            .find(|known| known.id == account)
            .map(|known| known.name.clone())
    }

    fn has_account(&self, account: InstanceId) -> Option<bool> {
        locked(&self.known)
            .as_ref()
            .map(|accounts| accounts.iter().any(|known| known.id == account))
    }

    async fn start_account(&self, account: InstanceId) -> Result<Account, ApiError> {
        let daemon = self.daemon()?;
        crate::handlers::instances::start(
            &daemon,
            StartInstance {
                instance: account.to_string(),
                wait: false,
            },
        )
        .await?;
        let accounts = self.accounts().await?;
        accounts
            .into_iter()
            .find(|known| known.id == account)
            .ok_or_else(|| ApiError::not_found("account", "?"))
    }

    async fn folders(&self, account: InstanceId) -> Result<Vec<OfferedFolder>, ApiError> {
        let daemon = self.daemon()?;
        let model = cm_model::InstanceId::from(account.as_uuid());
        let mut views = crate::handlers::folders::list(&daemon).await?;
        views.retain(|view| view.state == FolderState::Ok && view.instances.contains(&model));
        views.sort_by(|a, b| {
            (b.workspace_of == Some(model))
                .cmp(&(a.workspace_of == Some(model)))
                .then(b.created_at.cmp(&a.created_at))
        });
        let home = daemon.mcp.home().to_owned();
        Ok(views
            .into_iter()
            .map(|view| OfferedFolder {
                id: format!("f{}", view.id.as_uuid().simple()),
                name: super::folder_name(&view.path),
                location: super::shown_location(&view.path, &home),
                is_read_only: view.read_only.contains(&model),
                is_account_folder: view.workspace_of == Some(model),
                path: view.path,
            })
            .collect())
    }

    fn options(&self, account: InstanceId) -> AccountOptions {
        let Ok(daemon) = self.daemon() else {
            return super::super::options::cli_modes();
        };
        let skips = locked(&self.skip_permissions).contains(&account);
        options_from(daemon.chat.known.of(account), skips)
    }

    async fn avatar(&self, account: InstanceId) -> Result<Option<Small>, ApiError> {
        let daemon = self.daemon()?;
        let id = cm_model::InstanceId::from(account.as_uuid());
        let instance = daemon
            .store
            .call(move |store| store.instance(id))
            .await?
            .ok_or_else(|| ApiError::not_found("account", "?"))?;
        let Some(version) = instance.avatar else {
            locked(&self.avatars).remove(&account);
            return Ok(None);
        };
        if let Some(made) = locked(&self.avatars)
            .get(&account)
            .filter(|made| made.version == version)
        {
            return Ok(Some(made.clone()));
        }
        let folder = daemon.paths.instance_dir(id);
        let read = tokio::task::spawn_blocking(move || crate::avatar::file::read(&folder))
            .await
            .map_err(|_| ApiError::internal("reading the picture did not finish"))?;
        let png = match read {
            Ok(Some(png)) => png,
            Ok(None) => return Ok(None),
            Err(error) => {
                tracing::warn!(instance = %id, error = %crate::errors::Chain(&error), "could not read an account's picture for a phone");
                return Ok(None);
            }
        };
        let made = match crate::avatar::phone::small(png).await {
            Ok(made) => made,
            Err(error) => {
                tracing::warn!(instance = %id, code = %error.code, "could not make an account's picture small for a phone");
                return Ok(None);
            }
        };
        locked(&self.avatars).insert(account, made.clone());
        Ok(Some(made))
    }

    fn changes(&self) -> broadcast::Receiver<ComputerEvent> {
        self.changes.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use crate::chat::known_controls::AccountSeen;

    use super::*;

    fn choice(id: &str, label: &str) -> ModelChoice {
        ModelChoice {
            id: id.to_owned(),
            label: label.to_owned(),
            description: None,
        }
    }

    #[test]
    fn offers_what_the_accounts_conversations_reported() {
        let seen = AccountSeen {
            models: vec![
                choice("default", "Default (recommended)"),
                choice("opus", "opus"),
            ],
            default_model: Some("claude-opus-5-5".to_owned()),
            desktop_mode: Some(PermissionModeId::Auto),
        };
        let options = options_from(seen, false);
        let models: Vec<(&str, &str)> = options
            .models
            .iter()
            .map(|choice| (choice.id.as_str(), choice.label.as_str()))
            .collect();
        assert_eq!(
            models,
            vec![
                ("default", "Default (recommended)"),
                ("opus", "Opus"),
                ("claude-opus-5-5", "Opus 5.5"),
            ]
        );
        assert_eq!(options.model.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(options.mode, Some(PermissionModeId::Auto));
        assert_eq!(options.modes.len(), 5);
    }

    #[test]
    fn without_a_word_from_any_conversation_it_offers_what_it_did_before() {
        let options = options_from(AccountSeen::default(), false);
        assert_eq!(options, super::super::super::options::cli_modes());
        let skipping = options_from(AccountSeen::default(), true);
        assert_eq!(
            skipping.mode,
            Some(PermissionModeId::Bypass),
            "the account's own launch option"
        );
        let tab = AccountSeen {
            desktop_mode: Some(PermissionModeId::Plan),
            ..AccountSeen::default()
        };
        assert_eq!(
            options_from(tab, true).mode,
            Some(PermissionModeId::Plan),
            "a tab that named its mode was not started in full access"
        );
    }
}
