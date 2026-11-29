//! Whether phone remote control may go on. The preference `phoneRemote` lives in the database,
//! which any program of the same user can change; the keychain item also says when the person
//! turned it off, and only turning it on after the system verified the person clears that.

use cm_proto::{ApiError, ErrorCode, RemoteOutcome};

use super::{Actor, Secrets};
use crate::remote::audit::Entry;
use crate::remote::presence::Confirmed;

impl Actor {
    /// With the system's verification it may, which clears the keychain's word that it was
    /// turned off; without one, only when the keychain has no such word.
    pub(super) async fn may_turn_on(
        &mut self,
        confirmed: Option<Confirmed>,
    ) -> Result<(), ApiError> {
        if matches!(self.secrets, Secrets::Unread) {
            self.read_secrets().await;
        }
        let is_kept_off = self.pairings().is_some_and(|pairings| pairings.is_off);
        let Some(confirmed) = confirmed else {
            if is_kept_off {
                tracing::info!("phone remote control stays off until the person turns it on");
                return Err(ApiError::new(
                    ErrorCode::Cancelled,
                    "turning phone remote control on needs the system's verification",
                ));
            }
            return Ok(());
        };
        if is_kept_off {
            self.change_pairings(|pairings| pairings.is_off = false)
                .await
                .map_err(|error| error.to_api())?;
        }
        self.audit(confirmed.entry(), None, RemoteOutcome::Succeeded);
        self.audit(Entry::TurnedOn, None, RemoteOutcome::Succeeded);
        Ok(())
    }

    /// Writes into the keychain that the person turned phone remote control off; at worst it
    /// stays as it was, and the preference alone keeps it off.
    pub(super) async fn keep_off(&mut self) {
        if self.pairings().is_none_or(|pairings| pairings.is_off) {
            return;
        }
        if let Err(error) = self
            .change_pairings(|pairings| pairings.is_off = true)
            .await
        {
            let _ = error.to_api();
        }
    }

    /// At start: a preference that says on, against the keychain's word that the person turned
    /// it off, was changed around the daemon. Off it stays, and that is recorded.
    pub(super) fn keep_off_if_kept_off(&mut self) {
        if self.is_enabled && self.pairings().is_some_and(|pairings| pairings.is_off) {
            tracing::warn!(
                "the preference says phone remote control is on, the keychain that it was turned off"
            );
            self.is_enabled = false;
            self.audit(Entry::SwitchesMismatch, None, RemoteOutcome::Refused);
        }
    }
}
