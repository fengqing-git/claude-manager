//! `provider.*`: an account's agent of any provider that has no methods of its own, as Codex has.
//! Only the app's own windows may ask.

use std::sync::Arc;

use cm_model::{Instance, Provider};
use cm_proto::{
    ApiError, BrowserStatus, ClaudeInstructions, ClientKind, ErrorCode, ProviderModels,
    ProviderStatus, ProviderTarget, SaveProviderInstructions, SetProviderChatLimit,
    SignInToProvider, SubmitProviderCode, provider,
};

use super::codex::app_only;
use super::instructions::running_account;
use crate::daemon::Daemon;
use crate::providers::accounts::ProviderAccounts;
use crate::resolve;

pub(crate) async fn sign_in(
    daemon: &Daemon,
    client: ClientKind,
    params: SignInToProvider,
) -> Result<ProviderStatus, ApiError> {
    let (accounts, instance) = of(daemon, client, &params.instance, params.provider).await?;
    accounts.sign_in(&instance, params.way.checked()?).await
}

pub(crate) async fn open_sign_in_page(
    daemon: &Daemon,
    client: ClientKind,
    params: ProviderTarget,
) -> Result<BrowserStatus, ApiError> {
    let (accounts, instance) = of(daemon, client, &params.instance, params.provider).await?;
    accounts.open_sign_in_page(&instance).await
}

pub(crate) async fn submit_code(
    daemon: &Daemon,
    client: ClientKind,
    params: SubmitProviderCode,
) -> Result<ProviderStatus, ApiError> {
    let (accounts, instance) = of(daemon, client, &params.instance, params.provider).await?;
    accounts.submit_code(&instance, params.code).await
}

pub(crate) async fn cancel_sign_in(
    daemon: &Daemon,
    client: ClientKind,
    params: ProviderTarget,
) -> Result<(), ApiError> {
    let (accounts, instance) = of(daemon, client, &params.instance, params.provider).await?;
    accounts.cancel_sign_in(&instance).await
}

pub(crate) async fn sign_out(
    daemon: &Daemon,
    client: ClientKind,
    params: ProviderTarget,
) -> Result<ProviderStatus, ApiError> {
    let (accounts, instance) = of(daemon, client, &params.instance, params.provider).await?;
    accounts.sign_out(&instance).await
}

pub(crate) async fn refresh(
    daemon: &Daemon,
    client: ClientKind,
    params: ProviderTarget,
) -> Result<ProviderStatus, ApiError> {
    let (accounts, instance) = of(daemon, client, &params.instance, params.provider).await?;
    accounts.refresh(&instance).await
}

pub(crate) async fn try_again(
    daemon: &Daemon,
    client: ClientKind,
    params: ProviderTarget,
) -> Result<ProviderStatus, ApiError> {
    let (accounts, instance) = of(daemon, client, &params.instance, params.provider).await?;
    accounts.try_again(&instance).await
}

pub(crate) async fn models(
    daemon: &Daemon,
    client: ClientKind,
    params: ProviderTarget,
) -> Result<ProviderModels, ApiError> {
    let (accounts, instance) = of(daemon, client, &params.instance, params.provider).await?;
    Ok(accounts.models(instance.id))
}

pub(crate) async fn set_chat_limit(
    daemon: &Daemon,
    client: ClientKind,
    params: SetProviderChatLimit,
) -> Result<ProviderStatus, ApiError> {
    let (accounts, instance) = of(daemon, client, &params.instance, params.provider).await?;
    accounts.set_chat_limit(&instance, params.limit).await
}

pub(crate) async fn instructions(
    daemon: &Daemon,
    client: ClientKind,
    params: ProviderTarget,
) -> Result<ClaudeInstructions, ApiError> {
    of(daemon, client, &params.instance, params.provider).await?;
    let account = running_account(daemon, &params.instance).await?;
    account.instructions(params.provider).await
}

pub(crate) async fn save_instructions(
    daemon: &Daemon,
    client: ClientKind,
    params: SaveProviderInstructions,
) -> Result<ClaudeInstructions, ApiError> {
    of(daemon, client, &params.instance, params.provider).await?;
    let account = running_account(daemon, &params.instance).await?;
    account
        .save_instructions(params.provider, params.content, params.revision)
        .await
}

/// The account a `provider.*` request is about, which has one of `provider`, and who answers for
/// those.
async fn of<'a>(
    daemon: &'a Daemon,
    client: ClientKind,
    reference: &str,
    provider: Provider,
) -> Result<(&'a Arc<dyn ProviderAccounts>, Instance), ApiError> {
    app_only(client)?;
    let instance = resolve::instance(daemon, reference).await?;
    provider::require(&instance, provider)?;
    let accounts = daemon.provider(provider).ok_or_else(|| {
        let words = format!("{} has methods of its own", provider.name());
        ApiError::new(ErrorCode::Unavailable, words).with_param("provider", provider.name())
    })?;
    Ok((accounts, instance))
}
