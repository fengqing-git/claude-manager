//! What this daemon learned of each account's new conversations from its own: the models the
//! CLI's menu listed, the model the CLI picked when a conversation named none, and the mode the
//! person's newest conversation tab started in. Only what conversations reported or the desktop
//! asked for: nothing of the CLI's settings is read. In memory; a restart learns the models
//! again, and reads the mode back from the conversations it kept (`known_recall.rs`).

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard, PoisonError};

use cm_proto::chat::{ChatControls, InstanceId, ModelChoice, PermissionModeId};

/// Models kept for one account at most.
const MAX_MODELS: usize = 32;

/// What new conversations of one account start with, as far as this daemon saw.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct AccountSeen {
    /// The CLI's model menu, as a conversation of the account last listed it.
    pub(crate) models: Vec<ModelChoice>,
    /// The model the CLI ran a conversation on that named none.
    pub(crate) default_model: Option<String>,
    /// The mode the person's newest conversation tab started in; `None` when it named none, or
    /// none started since the daemon did.
    pub(crate) desktop_mode: Option<PermissionModeId>,
}

#[derive(Debug, Default)]
pub(crate) struct KnownControls {
    book: Mutex<Book>,
}

#[derive(Debug, Default)]
struct Book {
    accounts: HashMap<InstanceId, AccountSeen>,
    /// Accounts a tab started a new conversation of since the daemon started: what a restart
    /// read back gives way to them.
    started: HashSet<InstanceId>,
}

impl KnownControls {
    fn book(&self) -> MutexGuard<'_, Book> {
        // Plain values; whole after any panic.
        self.book.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A conversation of `instance` reported its controls. `is_unnamed`: it started without a
    /// model and no viewer picked one since, so the one it runs on is the CLI's own choice.
    pub(crate) fn saw(&self, instance: InstanceId, controls: &ChatControls, is_unnamed: bool) {
        let mut book = self.book();
        let seen = book.accounts.entry(instance).or_default();
        if !controls.models.is_empty() {
            seen.models = controls.models.iter().take(MAX_MODELS).cloned().collect();
        }
        if is_unnamed
            && controls.picked_model.is_none()
            && let Some(model) = controls.model.as_ref().filter(|model| !model.is_empty())
        {
            seen.default_model = Some(model.clone());
        }
    }

    /// The person started a new conversation tab of `instance` in `mode`.
    pub(crate) fn desktop_started(&self, instance: InstanceId, mode: Option<PermissionModeId>) {
        let mut book = self.book();
        book.started.insert(instance);
        book.accounts.entry(instance).or_default().desktop_mode = mode;
    }

    /// The mode the newest conversation tab of `instance` an earlier daemon kept started in,
    /// unless a tab started one since.
    pub(crate) fn recalled(&self, instance: InstanceId, mode: Option<PermissionModeId>) {
        let mut book = self.book();
        if !book.started.contains(&instance) {
            book.accounts.entry(instance).or_default().desktop_mode = mode;
        }
    }

    pub(crate) fn of(&self, instance: InstanceId) -> AccountSeen {
        self.book()
            .accounts
            .get(&instance)
            .cloned()
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(id: &str) -> ModelChoice {
        ModelChoice {
            id: id.to_owned(),
            label: id.to_owned(),
            description: None,
        }
    }

    #[test]
    fn keeps_the_menu_and_the_clis_own_pick_per_account() {
        let known = KnownControls::default();
        let work: InstanceId = "0194e3a0-0000-7000-8000-000000000001".parse().unwrap();
        let home: InstanceId = "0194e3a0-0000-7000-8000-000000000002".parse().unwrap();
        let listed = ChatControls {
            model: Some("claude-opus-5-5".to_owned()),
            models: vec![choice("default"), choice("sonnet")],
            ..ChatControls::default()
        };
        known.saw(work, &listed, true);
        let seen = known.of(work);
        assert_eq!(seen.models.len(), 2);
        assert_eq!(seen.default_model.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(known.of(home), AccountSeen::default());

        let named = ChatControls {
            model: Some("claude-sonnet-4-5".to_owned()),
            ..ChatControls::default()
        };
        known.saw(work, &named, false);
        let picked = ChatControls {
            picked_model: Some("sonnet".to_owned()),
            ..named
        };
        known.saw(work, &picked, true);
        let seen = known.of(work);
        assert_eq!(
            seen.default_model.as_deref(),
            Some("claude-opus-5-5"),
            "a model someone named is not the account's default"
        );
        assert_eq!(seen.models.len(), 2, "an empty menu keeps the last one");

        known.desktop_started(work, Some(PermissionModeId::Auto));
        assert_eq!(known.of(work).desktop_mode, Some(PermissionModeId::Auto));
        known.desktop_started(work, None);
        assert_eq!(known.of(work).desktop_mode, None);
    }

    #[test]
    fn what_a_restart_reads_back_gives_way_to_a_tab_started_since() {
        let known = KnownControls::default();
        let work: InstanceId = "0194e3a0-0000-7000-8000-000000000001".parse().unwrap();
        let home: InstanceId = "0194e3a0-0000-7000-8000-000000000002".parse().unwrap();
        known.recalled(work, Some(PermissionModeId::AcceptEdits));
        assert_eq!(
            known.of(work).desktop_mode,
            Some(PermissionModeId::AcceptEdits)
        );
        known.desktop_started(home, Some(PermissionModeId::Plan));
        known.recalled(home, Some(PermissionModeId::Auto));
        assert_eq!(
            known.of(home).desktop_mode,
            Some(PermissionModeId::Plan),
            "the tab's word is newer"
        );
        known.desktop_started(work, None);
        known.recalled(work, Some(PermissionModeId::Auto));
        assert_eq!(known.of(work).desktop_mode, None);
    }
}
