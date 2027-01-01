//! Whom an account's conversations are with, for its phones (remote.md, Codex). A phone hears of
//! the agents its features name ([`KnownProviders`]): an account with none of them is none to it,
//! and of one that has another too it hears nothing of that. One given `codex` says whom a new
//! conversation is with; any other knows accounts by their Claude, as before there was Codex.

use std::collections::HashMap;
use std::sync::Arc;

use cm_chat_proto::{
    ChatListPage, CodexBlock, CodexProblem, InstanceId, ProviderBlock, ProviderTrouble,
};
use cm_model::Provider;
use cm_proto::provider::wire;
use cm_remote::api::{
    Account, AccountDetail, AccountState, AccountStop, AccountSummary, AccountsOverview, ApiError,
    CodexStanding, ComputerEvent, Granted, KnownProviders, Missing, PhoneFeature, ProviderStanding,
};

use super::Machine;
use super::session::{Given, given_now};

/// Whether its app is of Codex's time or later: it reads a card's words by code, and the speeds of
/// a model. Whether it knows one of an account's agents is [`Granted::knows`].
pub(crate) fn knows_codex(given: &Granted) -> bool {
    given.has_feature(PhoneFeature::Codex)
}

pub(super) fn no_account() -> ApiError {
    ApiError::NotFound {
        what: Missing::Account,
    }
}

/// Whether a phone that knows `known` hears of `account`, as last read; one that was not read yet
/// is heard of.
pub(crate) fn hears_of(machine: &dyn Machine, account: InstanceId, known: KnownProviders) -> bool {
    machine
        .account(account)
        .is_none_or(|account| account.is_told_to(known))
}

/// What one phone hears of the accounts.
#[derive(Clone)]
pub(super) struct Ears {
    machine: Arc<dyn Machine>,
    given: Given,
}

impl Ears {
    pub(super) fn new(machine: Arc<dyn Machine>, given: Given) -> Self {
        Self { machine, given }
    }

    fn known(&self) -> KnownProviders {
        given_now(&self.given).known()
    }

    pub(super) fn hears_of(&self, account: InstanceId) -> bool {
        hears_of(self.machine.as_ref(), account, self.known())
    }

    /// Refuses an account this phone does not hear of, as one the computer does not have.
    pub(super) fn check(&self, account: InstanceId) -> Result<(), ApiError> {
        if self.hears_of(account) {
            Ok(())
        } else {
            Err(no_account())
        }
    }

    pub(super) fn account(&self, account: Account) -> Option<Account> {
        account.told_to(self.known())
    }

    fn summary(&self, summary: AccountSummary) -> Option<AccountSummary> {
        summary.told_to(self.known())
    }

    pub(super) fn overview(&self, mut overview: AccountsOverview) -> AccountsOverview {
        let accounts = std::mem::take(&mut overview.accounts).into_iter();
        overview.accounts = accounts
            .filter_map(|account| self.summary(account))
            .collect();
        overview
    }

    pub(super) fn detail(&self, mut detail: AccountDetail) -> Result<AccountDetail, ApiError> {
        let summary = self.summary(*detail.account).ok_or_else(no_account)?;
        detail.account = Box::new(summary);
        Ok(detail)
    }

    pub(super) fn stop(&self, stop: AccountStop) -> Result<AccountStop, ApiError> {
        match stop {
            AccountStop::Stopping { account } => Ok(AccountStop::Stopping {
                account: Box::new(self.summary(*account).ok_or_else(no_account)?),
            }),
            other => Ok(other),
        }
    }

    pub(super) fn chats(&self, page: &mut ChatListPage) {
        page.live.retain(|chat| self.hears_of(chat.chat.instance));
        page.recent.retain(|chat| self.hears_of(chat.chat.instance));
    }
}

/// The computer's events as one phone hears them.
pub(super) struct Hearing {
    ears: Ears,
    /// The accounts it was told are gone, or never heard of, as they were then: it may have been
    /// given more since.
    untold: HashMap<InstanceId, Account>,
}

impl Hearing {
    pub(super) fn new(ears: Ears) -> Self {
        let known = ears.machine.known().unwrap_or_default().into_iter();
        let untold = known
            .filter(|account| ears.account(account.clone()).is_none())
            .map(|account| (account.id, account))
            .collect();
        Self { ears, untold }
    }

    /// An account that has none of the agents a phone knows any more is gone for it, once; one
    /// that got one is new.
    pub(super) fn hears(&mut self, event: ComputerEvent) -> Option<ComputerEvent> {
        match event {
            ComputerEvent::AccountChanged { account } => {
                let id = account.id;
                if let Some(account) = self.ears.account(account.clone()) {
                    self.untold.remove(&id);
                    return Some(ComputerEvent::AccountChanged { account });
                }
                self.untold
                    .insert(id, account)
                    .is_none()
                    .then_some(ComputerEvent::AccountRemoved { account: id })
            }
            ComputerEvent::AccountRemoved { account } => {
                let untold = self.untold.remove(&account);
                let is_untold = untold.is_some_and(|untold| self.ears.account(untold).is_none());
                (!is_untold).then_some(ComputerEvent::AccountRemoved { account })
            }
            ComputerEvent::ChatListChanged { entry } => self
                .ears
                .hears_of(entry.listed.chat.instance)
                .then_some(ComputerEvent::ChatListChanged { entry }),
            other => Some(other),
        }
    }
}

/// Whom a new conversation of `account` is with: whom the phone names, else the first that the
/// account has. The computer settles it by the same rule as it starts.
pub(super) fn settle(
    account: Option<&Account>,
    asked: Option<cm_chat_proto::Provider>,
) -> Provider {
    if let Some(provider) = asked.and_then(cm_proto::provider::known) {
        return provider;
    }
    let Some(account) = account.filter(|account| !account.has_claude) else {
        return Provider::Claude;
    };
    let mut others = account.providers.iter();
    match account.codex {
        Some(_) => Provider::Codex,
        None => others
            .find_map(|other| cm_proto::provider::known(other.provider))
            .unwrap_or(Provider::Codex),
    }
}

/// Refuses what is asked of `provider` in an account that does not have it.
pub(super) fn check_has(account: Option<&Account>, provider: Provider) -> Result<(), ApiError> {
    let Some(account) = account else {
        return Ok(());
    };
    match provider {
        Provider::Claude if !account.has_claude => Err(ApiError::Invalid {
            field: "provider".to_owned(),
        }),
        Provider::Codex if account.codex.is_none() => {
            Err(blocked(account.id, CodexProblem::NotInstalled))
        }
        Provider::Antigravity if standing_of(account, provider).is_none() => {
            let problem = ProviderTrouble::NotInstalled;
            Err(blocked_by(account.id, provider, problem))
        }
        Provider::Claude | Provider::Codex | Provider::Antigravity => Ok(()),
    }
}

/// Refuses a new conversation that would only begin to end with why: with a provider the account
/// does not have, or with one that somebody has to see to first. One that is still being
/// installed is waited for, and how it stands in an account that does not run was seen long ago.
pub(super) fn check_can_begin(
    account: Option<&Account>,
    provider: Provider,
) -> Result<(), ApiError> {
    check_has(account, provider)?;
    let Some(account) = account else {
        return Ok(());
    };
    if account.state != AccountState::Running {
        return Ok(());
    }
    match provider {
        Provider::Claude => Ok(()),
        Provider::Codex => check_codex(account),
        Provider::Antigravity => check_other(account, provider),
    }
}

fn check_codex(account: &Account) -> Result<(), ApiError> {
    let problem = match account.codex {
        Some(CodexStanding::Failed) => CodexProblem::NotInstalled,
        Some(CodexStanding::SignedOut) => CodexProblem::SignedOut,
        Some(CodexStanding::SignInEnded) => CodexProblem::SignInEnded,
        Some(
            CodexStanding::SettingUp
            | CodexStanding::Ready
            | CodexStanding::Unread
            | CodexStanding::Unknown,
        )
        | None => return Ok(()),
    };
    Err(blocked(account.id, problem))
}

fn standing_of(account: &Account, provider: Provider) -> Option<ProviderStanding> {
    let mut others = account.providers.iter();
    others
        .find(|other| other.provider == wire(provider))
        .map(|other| other.standing)
}

/// The same of an agent that has no fields of its own.
fn check_other(account: &Account, provider: Provider) -> Result<(), ApiError> {
    let problem = match standing_of(account, provider) {
        Some(ProviderStanding::Failed) => ProviderTrouble::Failed,
        Some(ProviderStanding::SignedOut) => ProviderTrouble::SignedOut,
        Some(ProviderStanding::SignInEnded) => ProviderTrouble::SignInEnded,
        Some(ProviderStanding::KeyRefused) => ProviderTrouble::KeyRefused,
        Some(ProviderStanding::Suspended) => ProviderTrouble::Suspended,
        Some(
            ProviderStanding::SettingUp
            | ProviderStanding::Ready
            | ProviderStanding::Unread
            | ProviderStanding::Unknown,
        )
        | None => return Ok(()),
    };
    Err(blocked_by(account.id, provider, problem))
}

fn blocked_by(account: InstanceId, provider: Provider, problem: ProviderTrouble) -> ApiError {
    ApiError::ProviderBlocked {
        block: ProviderBlock {
            account,
            provider: wire(provider),
            problem,
        },
    }
}

fn blocked(account: InstanceId, problem: CodexProblem) -> ApiError {
    ApiError::CodexBlocked {
        block: CodexBlock {
            account,
            problem,
            server: None,
        },
    }
}

#[cfg(test)]
#[path = "whose_tests.rs"]
mod tests;
