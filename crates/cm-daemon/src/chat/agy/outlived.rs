//! A program may outlive its conversation's host: that one is over once its relay is, and only then
//! the keeper ends the program ([`super::left`]). As long as it runs it may keep its sign-in once
//! more, so whoever signs out waits for it (`crate::providers::end_conversations`). Nobody waits for
//! ever: the sign-in goes at last, and where the person signed out it goes again after the program.

use std::pin::pin;
use std::sync::Arc;

use cm_model::{Instance, InstanceId};
use cm_proto::{ProviderSignIn, ProviderStatus};
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::timeout;

use super::Around;
use super::left::LEFT_WAIT;

pub(super) async fn until_none_runs(around: &Arc<Around>, account: &Instance) {
    let id = account.id;
    let none = around.programs.until_none(id);
    // It was told to end before, and is given up a little later than this.
    if timeout(LEFT_WAIT, none).await.is_ok() {
        return;
    }
    tracing::warn!(instance = %id, "a program of an account's Antigravity still runs");
    let Some(status) = around.accounts.status(id) else {
        return;
    };
    let before = Before {
        status,
        sign_ins: around.accounts.sign_ins(id),
        changes: around.accounts.changes(),
    };
    // One that is opened from now on belongs to whoever signs in then.
    let gone = around.programs.until_these_go(id);
    let around = Arc::clone(around);
    tokio::spawn(sign_out_again(around, account.clone(), before, gone));
}

/// How the account was before whoever waits here goes on.
struct Before {
    status: ProviderStatus,
    sign_ins: u64,
    changes: broadcast::Receiver<InstanceId>,
}

/// Once the program is gone, where somebody is signed out since, and nobody signed in.
async fn sign_out_again(
    around: Arc<Around>,
    account: Instance,
    before: Before,
    gone: impl Future<Output = ()>,
) {
    let mut gone = pin!(gone);
    let accounts = &around.accounts;
    let Before {
        status: before,
        sign_ins,
        mut changes,
    } = before;
    let mut has_begun = is_signing_in(&before);
    loop {
        tokio::select! {
            () = &mut gone => break,
            changed = changes.recv() => match changed {
                Ok(changed) if changed != account.id => continue,
                Ok(_) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return,
            },
        }
        let now = accounts.status(account.id);
        has_begun |= now.as_ref().is_some_and(is_signing_in);
    }
    let Some(now) = accounts.status(account.id) else {
        return;
    };
    has_begun |= is_signing_in(&now);
    let is_signed_out = accounts.sign_ins(account.id) != sign_ins;
    if has_begun || !is_signed_out || !is_gone_or_back(&before.sign_in, &now.sign_in) {
        return;
    }
    tracing::info!(instance = %account.id, "a program that outlived a sign-out from Antigravity is gone; signing out again");
    if let Err(error) = accounts.sign_out(&account).await {
        tracing::warn!(instance = %account.id, code = %error.code, "could not sign out of Antigravity again");
    }
}

fn is_signing_in(status: &ProviderStatus) -> bool {
    status.signing_in.is_some()
}

/// Whether nobody is signed in, or, as far as `agy` names them, the same person as before: the
/// program may have kept their sign-in, also one that is over by now.
fn is_gone_or_back(before: &ProviderSignIn, now: &ProviderSignIn) -> bool {
    match (now, email(before), email(now)) {
        (ProviderSignIn::SignedOut, _, _) => true,
        (_, Some(before), Some(now)) => before.zip(now).is_none_or(|(before, now)| before == now),
        _ => false,
    }
}

fn email(sign_in: &ProviderSignIn) -> Option<Option<&str>> {
    match sign_in {
        ProviderSignIn::Account { email, .. } | ProviderSignIn::Ended { email } => {
            Some(email.as_deref())
        }
        ProviderSignIn::Unread
        | ProviderSignIn::SignedOut
        | ProviderSignIn::ApiKey { .. }
        | ProviderSignIn::LeftBehind
        | ProviderSignIn::Unknown => None,
    }
}
