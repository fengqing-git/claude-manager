//! `instructions.*`: an account's `~/.claude/CLAUDE.md` inside its Linux. Neither method
//! starts Linux; while it is not running they answer `instance_not_running`.

use cm_model::Instance;
use cm_proto::{
    ApiError, ClaudeInstructions, ErrorCode, InstanceState, InstanceTarget, SetClaudeInstructions,
};

use crate::daemon::Daemon;
use crate::resolve;
use crate::runtime::Account;

pub(crate) async fn get(
    daemon: &Daemon,
    params: InstanceTarget,
) -> Result<ClaudeInstructions, ApiError> {
    let account = running_account(daemon, &params.instance).await?;
    account.claude_instructions().await
}

pub(crate) async fn set(
    daemon: &Daemon,
    params: SetClaudeInstructions,
) -> Result<ClaudeInstructions, ApiError> {
    let account = running_account(daemon, &params.instance).await?;
    account
        .save_claude_instructions(params.content, params.revision)
        .await
}

/// The account `reference` names, whose Linux is running: `instance_not_running` otherwise.
pub(crate) async fn running_account(daemon: &Daemon, reference: &str) -> Result<Account, ApiError> {
    let (instance, handle) = resolve::handle(daemon, reference).await?;
    let is_running = handle.with_status(|status| matches!(status.state, InstanceState::Running));
    match handle.account() {
        Some(account) if is_running => Ok(account.clone()),
        _ => Err(not_running(&instance)),
    }
}

fn not_running(instance: &Instance) -> ApiError {
    ApiError::new(ErrorCode::InstanceNotRunning, "Linux is not running")
        .with_param("account", instance.slot.command())
}
