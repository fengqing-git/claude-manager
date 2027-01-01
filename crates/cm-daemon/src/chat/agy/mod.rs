//! The runners of conversations with Antigravity, Google's agent, through its CLI `agy`
//! (`docs/agy.md`). The service reaches one as it reaches Claude's: the same handle, supervisor
//! and messages, with another task behind them. The engine ([`cm_chat::agy`]) makes the
//! conversation of what the program says, and the runner does what it asks.
//!
//! `agy acp` runs in the account's Linux, one program for each conversation, and ends as soon as
//! nobody listens to it. So a small program of ours, the keeper, has it there
//! (`apps/desktop/guest/agy`), and what runs in the host is only the way to that one: a way that
//! breaks is opened again and goes on after the last line that was read ([`wire`]). A program
//! that nothing needs may be ended to make room for another conversation's ([`programs`]); the
//! next message starts it again.
//!
//! `agy` keeps the conversation itself, and none of what it cannot tell again is kept but by this
//! app ([`kept`]).

mod apply;
mod ask;
mod closing;
mod images;
mod inbox;
pub(crate) mod kept;
mod left;
mod lifecycle;
mod lines;
mod link;
mod listed;
mod news;
mod outlived;
mod program;
mod programs;
mod refusals;
mod resting;
mod runner;
mod saying;
mod settings;
mod spawn;
mod status;
#[cfg(test)]
mod tests;
mod wire;
mod worktree;

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use cm_model::{Instance, InstanceId, Provider};
use cm_proto::ApiError;

pub(crate) use self::listed::Listing;
use self::programs::Programs;
use super::handle::{RoleOpener, RunnerHandle, RunnerStart};
use super::runners::{Runner, RunnerConfig, Starter};
use super::supervisor::Spawn;
use crate::chat_host::Host;
use crate::mcp::agy::opening::ConversationTools;
use crate::providers::accounts::ProviderAccounts;

/// The folder that is the account's own in the app's data.
pub(crate) type AccountFolder = Arc<dyn Fn(InstanceId) -> PathBuf + Send + Sync>;

/// Where else a conversation may be open. Two programs that have the same one write over each
/// other's words, so one waits until the other is gone.
#[async_trait]
pub(crate) trait Elsewhere: Send + Sync {
    /// Why no program may open `conversation` of `account` here now.
    async fn refuse(&self, account: InstanceId, conversation: &str) -> Result<(), ApiError>;
}

/// Nowhere else.
#[async_trait]
impl Elsewhere for () {
    async fn refuse(&self, _: InstanceId, _: &str) -> Result<(), ApiError> {
        Ok(())
    }
}

/// What every conversation works with.
pub(crate) struct Around {
    pub(crate) opener: Arc<dyn RoleOpener>,
    pub(crate) accounts: Arc<dyn ProviderAccounts>,
    pub(crate) listing: Arc<dyn Listing>,
    pub(crate) folder: AccountFolder,
    pub(crate) elsewhere: Arc<dyn Elsewhere>,
    pub(crate) tools: Arc<dyn ConversationTools>,
    programs: Arc<Programs>,
}

/// How many programs an account may have at once where nothing says so.
const USUAL_LIMIT: u32 = 2;

impl Around {
    /// How many programs `account` may have at once.
    fn places(&self, account: InstanceId) -> (u32, usize) {
        let status = self.accounts.status(account);
        let limit = status.and_then(|status| Some(status.chat_limit?.limit));
        let limit = limit.unwrap_or(USUAL_LIMIT);
        (limit, usize::try_from(limit).unwrap_or(usize::MAX))
    }
}

/// Starts conversations with Antigravity, each in an account whose own is ready.
pub(crate) struct AgyStarter(Arc<Around>);

impl AgyStarter {
    pub(crate) fn new(
        opener: Arc<dyn RoleOpener>,
        accounts: Arc<dyn ProviderAccounts>,
        listing: Arc<dyn Listing>,
        folder: AccountFolder,
        elsewhere: Arc<dyn Elsewhere>,
        tools: Arc<dyn ConversationTools>,
    ) -> Self {
        Self(Arc::new(Around {
            opener,
            accounts,
            listing,
            folder,
            elsewhere,
            tools,
            programs: Arc::default(),
        }))
    }

    fn spawn(&self) -> Spawn {
        let around = Arc::clone(&self.0);
        Arc::new(move |start, recovery, hold, status| {
            spawn::spawn(start, Arc::clone(&around), recovery, hold, status)
        })
    }
}

#[async_trait]
impl Starter for AgyStarter {
    fn start(&self, host: Arc<Host>, config: RunnerConfig) -> Result<Arc<dyn Runner>, ApiError> {
        let start = RunnerStart {
            host,
            opener: Arc::clone(&self.0.opener),
            config,
        };
        Ok(Arc::new(RunnerHandle::start_with(start, self.spawn())?))
    }

    async fn until_none_runs(&self, account: &Instance, _: Provider) {
        outlived::until_none_runs(&self.0, account).await;
    }
}
