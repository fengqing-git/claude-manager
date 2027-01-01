//! Bringing an account to where a conversation with its agy can begin.

use cm_model::Instance;
use cm_proto::{ApiError, ErrorCode, ProviderProblem, ProviderSignIn, provider};

use super::known::Known;
use super::switched_off::switched_off;
use super::{AGY, refusal};
use crate::auth::Auth;
use crate::instance::{InstanceHandle, not_running, up};

/// Has Linux up and agy installed. Not for an account without agy, nor for one that may not
/// start: neither gets as far as Linux.
pub(super) async fn install(
    instance: &Instance,
    handle: &InstanceHandle,
    auth: &Auth,
) -> Result<(), ApiError> {
    if !instance.has(AGY) {
        return Err(provider::missing(AGY));
    }
    let _linux = up(instance, handle, auth).await?;
    let account = handle.account().ok_or_else(|| not_running(instance))?;
    account.agy_ready().await
}

/// What keeps everybody from beginning one, by what is known: the person has to do something.
pub(super) fn problem(known: &Known, account: &str) -> Result<(), ApiError> {
    let error = match &known.seen.problem {
        None | Some(ProviderProblem::Unknown) => return Ok(()),
        Some(ProviderProblem::Suspended {
            words, appeal_page, ..
        }) => switched_off(words, appeal_page.as_deref(), account),
        // Another service may say so of one request: the next one shows whether it still does.
        Some(ProviderProblem::KeyRefused { .. }) if known.goes_elsewhere() => return Ok(()),
        Some(ProviderProblem::KeyRefused { words, .. }) => {
            let message = "the key kept for agy was refused";
            refusal(ErrorCode::ProviderKeyRefused, message, account)
                .with_param("detail", words.as_str())
        }
        Some(ProviderProblem::SettingsBroken { file, words }) => {
            let message = "agy cannot read the person's settings";
            let error = refusal(ErrorCode::ProviderSettingsBroken, message, account)
                .with_param("file", file.as_str());
            match words {
                Some(words) => error.with_param("detail", words.as_str()),
                None => error,
            }
        }
    };
    Err(error)
}

pub(super) fn is_anybody(sign_in: &ProviderSignIn) -> bool {
    match sign_in {
        ProviderSignIn::ApiKey { .. } | ProviderSignIn::Account { .. } => true,
        ProviderSignIn::Unread
        | ProviderSignIn::SignedOut
        | ProviderSignIn::LeftBehind
        | ProviderSignIn::Ended { .. }
        | ProviderSignIn::Unknown => false,
    }
}

pub(super) fn signed_out(account: &str) -> ApiError {
    let message = "nobody is signed in to the account's agy";
    refusal(ErrorCode::ProviderSignedOut, message, account)
}
