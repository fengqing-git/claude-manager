//! `remote.pairBegin` and `remote.pairCancel` inside the subsystem, the pairing's timeouts, and
//! what is left of a pairing once it ended. Answering is in `answer.rs`.

use cm_proto::{ApiError, ErrorCode, MAX_PAIRED_PHONES, PairingQr, PairingView};
use cm_remote::{DeviceId, PairingInvite, PairingOffer, PairingRefusalReason, StaticKeypair};
use tokio::time::Instant;

use super::{Actor, Secrets};
use crate::remote::audit::Entry;
use crate::remote::pairing::{Begun, Pairing};
use crate::remote::presence::Binding;
use crate::remote::secrets::Pairings;
use crate::remote::server::SignInCode;

impl Actor {
    /// What has to hold before the system is asked to verify the person for a QR code, so that
    /// they are not asked for nothing; it changes nothing but reading the keychain.
    pub(super) async fn check_begin(&mut self) -> Result<(), ApiError> {
        if !self.is_enabled {
            return Err(ApiError::invalid_request("phone remote control is off"));
        }
        if !self.member.is_signed_in() {
            return Err(ApiError::new(
                ErrorCode::AuthRequired,
                "sign in to Claude Manager first",
            ));
        }
        if matches!(self.secrets, Secrets::Failed | Secrets::Unread) {
            self.read_secrets().await;
        }
        if matches!(self.secrets, Secrets::Failed) {
            return Err(ApiError::new(
                ErrorCode::KeychainFailed,
                "the keychain could not read the phone pairings",
            )
            .with_param("reason", "phone_pairings"));
        }
        if self.rows.len() >= MAX_PAIRED_PHONES {
            return Err(phone_limit());
        }
        Ok(())
    }

    /// The first half of `remote.pairBegin`, once the system verified the person under
    /// `ticket`: the identity key on first use, and the end of any pairing under way. Returns
    /// the generation [`Actor::finish_begin`] takes.
    pub(in crate::remote) async fn prepare_begin(&mut self, ticket: u64) -> Result<u64, ApiError> {
        if self.begin_binding.as_ref().map(Binding::ticket) != Some(ticket) {
            return Err(replaced());
        }
        self.begin_binding = None;
        self.check_begin().await?;
        if self.pairings().is_none() {
            let Some(Some(user)) = self.member.user.clone() else {
                return Err(crate::auth::errors_unreachable());
            };
            let pairings = Pairings::create(user)
                .map_err(|error| crate::errors::internal("could not make a key", &error))?;
            self.keep
                .save_pairings(&pairings)
                .await
                .map_err(|error| error.to_api())?;
            tracing::info!("made this computer's phone remote identity");
            self.secrets = Secrets::Read(Some(pairings));
        }
        self.end_pairing(PairingRefusalReason::Expired);
        self.drop_pairing().await;
        self.is_beginning = true;
        self.begin_generation += 1;
        self.reconcile_link();
        Ok(self.begin_generation)
    }

    /// The second half: the server's sign-in code makes the QR code.
    pub(in crate::remote) fn finish_begin(
        &mut self,
        generation: u64,
        made: Result<(SignInCode, Begun), ApiError>,
    ) -> Result<PairingQr, ApiError> {
        if generation != self.begin_generation || !self.is_beginning {
            return Err(replaced());
        }
        self.is_beginning = false;
        let made = made.and_then(|(code, begun)| {
            self.invite(&code)
                .map(|invite| (invite, code.expires_at, begun))
        });
        let (invite, expires_at, begun) = match made {
            Ok(made) => made,
            Err(error) => {
                self.reconcile_link();
                return Err(error);
            }
        };
        let pairing = Pairing::begin(invite, expires_at, begun, Instant::now());
        let qr = pairing.qr();
        let expires_at = pairing.expires_at();
        self.pairing = Some(pairing);
        self.reconcile_link();
        match (qr, expires_at) {
            (Some(qr), Some(expires_at)) => Ok(PairingQr { qr, expires_at }),
            _ => Err(ApiError::internal("the pairing ended at once")),
        }
    }

    fn invite(&self, code: &SignInCode) -> Result<PairingInvite, ApiError> {
        let identity = self
            .pairings()
            .map(|pairings| pairings.identity.public())
            .ok_or_else(|| ApiError::internal("no identity key"))?;
        let server = self
            .server
            .url()
            .map(|url| url.origin().ascii_serialization())
            .ok_or_else(|| ApiError::invalid_request("this daemon has no account server"))?;
        let device = self
            .server
            .device()
            .ok_or_else(|| ApiError::invalid_request("this computer has no device id"))?;
        let offer = PairingOffer::new(identity)
            .map_err(|error| crate::errors::internal("could not make a pairing offer", &error))?;
        PairingInvite::new(&server, code.code(), device, offer)
            .map_err(|error| crate::errors::internal("could not make a pairing invite", &error))
    }

    /// `remote.pairCancel`.
    pub(in crate::remote) async fn cancel_pairing(&mut self) {
        let was_requested = self
            .pairing
            .as_ref()
            .is_some_and(|pairing| pairing.requester().is_some());
        if self.pairing.as_ref().is_some_and(Pairing::is_waiting) {
            self.delete_sign_in_code();
        }
        self.end_pairing(PairingRefusalReason::Declined);
        if was_requested {
            self.audit(
                Entry::PairingRefused,
                None,
                cm_proto::RemoteOutcome::Refused,
            );
        }
        self.drop_pairing().await;
        self.begin_binding = None;
        self.is_beginning = false;
        self.begin_generation += 1;
        self.reconcile_link();
    }

    /// Refuses a phone that asked, with `reason`.
    pub(super) fn end_pairing(&mut self, reason: PairingRefusalReason) {
        if let Some(requester) = self.pairing.as_ref().and_then(Pairing::requester) {
            self.refuse_pairing(requester, reason);
        }
    }

    /// Lets the pairing go: the phones that asked and never paired are removed from the member,
    /// and its offer is kept a while for requests still on their way.
    pub(super) async fn drop_pairing(&mut self) {
        if let Some(pairing) = &mut self.pairing
            && pairing.is_open()
        {
            pairing.finish(PairingView::Refused);
        }
        self.settle_pairing().await;
        if let Some(pairing) = self.pairing.take() {
            self.late = pairing.into_late();
        }
    }

    /// Once the pairing ended, the phones that asked with its secret, joined the member with
    /// its QR code and did not pair are removed from the member.
    pub(super) async fn settle_pairing(&mut self) {
        let unpaired = self
            .pairing
            .as_mut()
            .map(Pairing::take_unpaired)
            .unwrap_or_default();
        for device in unpaired {
            self.unpaired(device).await;
        }
    }

    /// Whether a request with no pairing to take it was made with the offer of one that just
    /// ended; then whether its phone joined the member with that QR code.
    pub(super) fn late_request(
        &self,
        identity: &StaticKeypair,
        from: DeviceId,
        handshake: &[u8],
        now: Instant,
    ) -> Option<bool> {
        self.pairing
            .as_ref()
            .and_then(Pairing::late)
            .or(self.late.as_ref())
            .and_then(|late| late.admits(identity, from, handshake, now))
    }

    pub(super) fn tick_pairing(&mut self, now: Instant) {
        let Some(pairing) = &mut self.pairing else {
            return;
        };
        let (is_changed, requester) = pairing.tick(now);
        if let Some(requester) = requester {
            self.refuse_pairing(requester, PairingRefusalReason::Expired);
        }
        if is_changed {
            tracing::info!("the pairing ran out of time");
            self.audit(
                Entry::PairingExpired,
                None,
                cm_proto::RemoteOutcome::Refused,
            );
            self.reconcile_link();
        }
    }

    /// The server's sign-in code is used or no longer shown: it stops working.
    pub(super) fn delete_sign_in_code(&self) {
        let server = std::sync::Arc::clone(&self.server);
        tokio::spawn(async move {
            if let Err(error) = server.delete_sign_in_code().await {
                tracing::info!(code = %error.code, "could not end the phone sign-in code");
            }
        });
    }
}

pub(super) fn phone_limit() -> ApiError {
    ApiError::new(
        ErrorCode::PhoneLimitReached,
        "this computer has as many phones as it may",
    )
    .with_param("limit", MAX_PAIRED_PHONES)
}

fn replaced() -> ApiError {
    ApiError::new(
        ErrorCode::Cancelled,
        "another pairing replaced this one, or it was cancelled",
    )
}
