//! An account's agents that are kept the general way, as the rest of the daemon asks for them.
//! Claude and Codex have ways of their own (`crate::engines`, `crate::codex`).

use std::sync::Arc;

use async_trait::async_trait;
use cm_chat_proto::ModelChoice;
use cm_model::{Instance, InstanceId, Provider};
use cm_proto::{
    ApiError, BrowserStatus, ProviderModels, ProviderProblem, ProviderQuota, ProviderSignIn,
    ProviderSignInWay, ProviderStatus,
};
use cm_store::{ProviderSeen, StagedRestore, StoreError};
use tokio::sync::broadcast;

use crate::daemon::Daemon;

#[async_trait]
#[allow(dead_code, reason = "no conversation is with one of these yet")]
pub(crate) trait ProviderAccounts: Send + Sync {
    /// As last seen; neither this nor the next three start Linux.
    fn status(&self, account: InstanceId) -> Option<ProviderStatus>;
    fn models(&self, account: InstanceId) -> ProviderModels;
    fn quota(&self, account: InstanceId) -> Option<ProviderQuota>;
    fn is_up(&self, account: InstanceId) -> bool;
    /// How often whom the account's agent works as has changed since the daemon started: a program
    /// begun at another count still works as whoever it was then. Neither starts Linux nor is
    /// kept.
    fn sign_ins(&self, account: InstanceId) -> u64;
    /// Each account whose status, models or quota changed.
    fn changes(&self) -> broadcast::Receiver<InstanceId>;
    /// What a conversation waits for before its program starts: Linux up, the program installed,
    /// somebody signed in and no `problem`. Starts Linux.
    async fn ready(&self, account: InstanceId) -> Result<(), ApiError>;
    /// A turn is over, or somebody looks: the quota is read once, soon. Nobody waits for it.
    fn need_quota(&self, account: InstanceId);
    /// What a conversation heard of it.
    fn heard(&self, account: InstanceId, news: ProviderNews);
    /// `way` as [`ProviderSignInWay::checked`] left it.
    async fn sign_in(
        &self,
        account: &Instance,
        way: ProviderSignInWay,
    ) -> Result<ProviderStatus, ApiError>;
    /// Shows the page of the sign-in under way once more, in the account's browser.
    async fn open_sign_in_page(&self, account: &Instance) -> Result<BrowserStatus, ApiError>;
    /// The code that the page showed.
    async fn submit_code(
        &self,
        account: &Instance,
        code: String,
    ) -> Result<ProviderStatus, ApiError>;
    async fn cancel_sign_in(&self, account: &Instance) -> Result<(), ApiError>;
    async fn sign_out(&self, account: &Instance) -> Result<ProviderStatus, ApiError>;
    /// Reads again who is signed in, the models and the quota.
    async fn refresh(&self, account: &Instance) -> Result<ProviderStatus, ApiError>;
    /// The person says that what `problem` names is over.
    async fn try_again(&self, account: &Instance) -> Result<ProviderStatus, ApiError>;
    /// `None` for the usual one.
    async fn set_chat_limit(
        &self,
        account: &Instance,
        limit: Option<u32>,
    ) -> Result<ProviderStatus, ApiError>;
    /// Gives the account one, and has it installed with the next start of Linux or at once.
    async fn add(&self, account: InstanceId) -> Result<Instance, ApiError>;
    async fn remove(&self, account: &Instance, deletes_records: bool) -> Result<Removed, ApiError>;
}

/// What became of taking one out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Removed {
    pub(crate) instance: Instance,
    /// As [`cm_proto::ProviderRemoved::set_aside`].
    pub(crate) set_aside: Option<String>,
}

impl From<Instance> for Removed {
    fn from(instance: Instance) -> Self {
        Self {
            instance,
            set_aside: None,
        }
    }
}

/// Whether an account's `provider` is kept the general way.
pub(crate) const fn is_general(provider: Provider) -> bool {
    match provider {
        Provider::Claude | Provider::Codex => false,
        Provider::Antigravity => true,
    }
}

/// How each agent of the account that is kept the general way shows: as `seen` has it, or not
/// looked at yet.
pub(crate) fn shown(instance: &Instance, seen: &[ProviderStatus]) -> Vec<ProviderStatus> {
    let general = instance
        .providers()
        .filter(|provider| is_general(*provider));
    general
        .map(|provider| {
            let seen = seen.iter().find(|status| status.provider == provider);
            seen.cloned()
                .unwrap_or_else(|| ProviderStatus::unread(provider))
        })
        .collect()
}

/// As [`shown`], of an account that came in a copy or a backup just now: no sign-in is ever part
/// of either.
pub(crate) fn left_behind(instance: &Instance) -> Vec<ProviderStatus> {
    let mut all = shown(instance, &[]);
    for status in &mut all {
        status.sign_in = ProviderSignIn::LeftBehind;
    }
    all
}

/// Saves that with the account.
pub(crate) fn save_left_behind(
    restore: &mut StagedRestore<'_>,
    instance: &Instance,
) -> Result<(), StoreError> {
    for status in left_behind(instance) {
        let sign_in = serde_json::to_string(&status.sign_in).ok();
        restore.save_provider_seen(
            instance.id,
            status.provider,
            ProviderSeen::SignIn,
            sign_in.as_deref(),
        )?;
    }
    Ok(())
}

/// What a conversation tells of the account's agent.
#[allow(dead_code, reason = "no conversation is with one of these yet")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProviderNews {
    Problem(ProviderProblem),
    SignedOut,
    /// A turn went through: what it was refused for before is over.
    Worked,
    Models {
        models: Vec<ModelChoice>,
        default_model: Option<String>,
    },
}

impl Daemon {
    /// The accounts' agents of `provider`; `None` for Claude and Codex.
    pub(crate) fn provider(&self, provider: Provider) -> Option<&Arc<dyn ProviderAccounts>> {
        match provider {
            Provider::Claude | Provider::Codex => None,
            Provider::Antigravity => Some(&self.antigravity),
        }
    }
}
