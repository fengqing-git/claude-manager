//! Agreeing, per organization, that the app answers Claude Code's question about a conversation
//! another account started, by copying it to the account going on with it
//! (`docs/cross-account.md`). The consents are preferences that only the app's windows change;
//! taking one back counts at once.

mod standing;

use cm_model::{CrossAccountConsent, Preferences};
use cm_proto::{ApiError, ClientKind, SetCrossAccountConsent};
use jiff::Timestamp;
use tokio::sync::watch;
use uuid::Uuid;

pub(crate) use self::standing::{Standing, standing};
use crate::daemon::Daemon;
use crate::errors::api;
use crate::handlers::preferences;
use crate::remote::handlers::app_only;

const SET_CONSENT: &str = "crossAccount.setConsent";

/// Whether the app answers Claude Code's question for the person where they agreed. Off until it
/// has been tried on the question as Claude Code asks it between two real accounts: until then
/// the person always answers, with the app saying what happened, and 協作 starts a new
/// conversation where the sign-in differs.
pub(crate) const ANSWERS: bool = false;

pub(crate) async fn set_consent(
    daemon: &Daemon,
    params: SetCrossAccountConsent,
    client: ClientKind,
) -> Result<Preferences, ApiError> {
    app_only(client, SET_CONSENT)?;
    let updated = daemon
        .store
        .call(move |store| {
            let mut preferences = store.load_preferences()?;
            change(&mut preferences, params, Timestamp::now());
            if let Err(error) = preferences.validate() {
                return Ok(Err(api(error)));
            }
            store.save_preferences(&preferences)?;
            Ok(Ok(preferences))
        })
        .await??;
    preferences::publish(daemon, &updated);
    tracing::info!(agreed = params.agreed, "a cross-account consent changed");
    Ok(updated)
}

/// Agreeing again keeps the first time; taking it back forgets it.
fn change(preferences: &mut Preferences, params: SetCrossAccountConsent, now: Timestamp) {
    let consents = &mut preferences.cross_account_consents;
    let is_known = consents
        .iter()
        .any(|consent| consent.organization == params.organization);
    if params.agreed && !is_known {
        consents.push(CrossAccountConsent {
            organization: params.organization,
            agreed_at: now,
        });
    } else if !params.agreed {
        consents.retain(|consent| consent.organization != params.organization);
    }
}

/// Whether the person agrees now for `organization`.
pub(crate) fn has_agreed(daemon: &Daemon, organization: Uuid) -> bool {
    daemon
        .preferences
        .borrow()
        .has_cross_account_consent(organization)
}

/// Whether the person agreed for an organization, as the preferences say now.
#[derive(Clone)]
pub(crate) struct Consents(watch::Receiver<Preferences>);

impl Consents {
    pub(crate) fn new(daemon: &Daemon) -> Self {
        Self(daemon.preferences.subscribe())
    }

    pub(crate) fn has_agreed(&self, organization: Uuid) -> bool {
        self.0.borrow().has_cross_account_consent(organization)
    }
}

#[cfg(test)]
mod tests;
