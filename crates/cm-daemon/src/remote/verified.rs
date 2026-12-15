//! The requests that have the system verify the person first: showing a QR code, allowing a
//! pairing with full access on, turning switches on and turning phone remote control on. Each
//! takes the one dialog the gate allows, binds it to what it is for with a ticket from the
//! subsystem, and hands the subsystem the answer only with that ticket.

use cm_model::Language;
use cm_proto::{
    AnswerPairing, ApiError, ErrorCode, PairedPhone, PairingQr, PairingView, UpdatePairedPhone,
};

use super::actor::Target;
use super::pairing::Begun;
use super::presence::{self, Asking, Checked, Confirmed, Purpose, Ticket};
use super::removals::Known;
use super::switches::SwitchChange;
use super::{Answer, Command, Grant, Remote};
use crate::connection::ConnectionId;
use tokio_util::sync::CancellationToken;

impl Remote {
    /// Has the system verify the person before phone remote control is turned on; `None` when
    /// it is on already, so there is nothing to verify.
    pub(crate) async fn confirm_turning_on(&self) -> Result<Option<Confirmed>, ApiError> {
        let Some(ticket) = self
            .ask(|reply| Command::Confirm(Target::TurnOn, reply))
            .await??
        else {
            return Ok(None);
        };
        let asking = self.gate.begin().map_err(|refusal| refusal.error)?;
        self.check(&asking, &ticket, None)
            .await?
            .map(Some)
            .ok_or_else(|| ApiError::new(ErrorCode::Cancelled, "phone remote control changed"))
    }

    /// Has the system verify the person before developer mode is turned on. A computer with
    /// nothing to verify with refuses (`presence_unavailable`): plugins nobody reviewed don't
    /// start on the app's own confirmation.
    pub(crate) async fn confirm_developer_mode(&self) -> Result<(), ApiError> {
        let asking = self.gate.begin().map_err(|refusal| refusal.error)?;
        let reason = presence::reason(Purpose::DeveloperMode, "", self.language());
        match asking.confirm(&reason, &CancellationToken::new()).await {
            Checked::Confirmed(Confirmed::BySystem) => Ok(()),
            Checked::Confirmed(Confirmed::InAppOnly) => Err(ApiError::new(
                ErrorCode::PresenceUnavailable,
                "this computer has no way to verify the person",
            )),
            Checked::Ended => Err(ApiError::new(
                ErrorCode::Cancelled,
                "the verification ended",
            )),
            Checked::Refused(refusal) => {
                tracing::info!(code = %refusal.error.code, "the person was not verified for developer mode");
                Err(refusal.error)
            }
        }
    }

    /// The system verifies the person before anything is asked of the server: the QR code
    /// carries the member's sign-in code. Then the member's devices are listed, before the code
    /// exists, so that a phone that signs in with it is known for one that did. Only one
    /// `remote.pairBegin` asks the server at a time, so the code shown is the one it issued last.
    pub(crate) async fn begin_pairing(
        &self,
        connection: ConnectionId,
    ) -> Result<PairingQr, ApiError> {
        let asking = self.gate.begin().map_err(|refusal| refusal.error)?;
        let _one_at_a_time = self.beginning.lock().await;
        let ticket = self
            .ask(|reply| Command::Confirm(Target::Begin, reply))
            .await??
            .ok_or_else(|| ApiError::internal("a QR code always needs verifying"))?;
        let confirmed = self
            .check(&asking, &ticket, None)
            .await?
            .ok_or_else(replaced)?;
        drop(asking);
        self.audit(confirmed.entry(), None).await;
        let generation = self
            .ask(|reply| Command::PrepareBegin(ticket.id, reply))
            .await??;
        let made = match self.server.devices().await {
            Ok(devices) => self.server.create_sign_in_code().await.map(|code| {
                let begun = Begun {
                    by: connection,
                    confirmed,
                    known: Known::listed(&devices),
                };
                (code, begun)
            }),
            Err(error) => Err(error),
        };
        self.ask(|reply| Command::FinishBegin(generation, made, reply))
            .await?
    }

    /// Refusing asks nothing more, nor does allowing: the system verified the person for the QR
    /// code, and only `connection`, which asked for it, may allow. Full access on as the phone
    /// is added has the system verify the person once more, and changes nothing unless it does.
    pub(crate) async fn answer_pairing(
        &self,
        answer: AnswerPairing,
        connection: ConnectionId,
    ) -> Result<PairingView, ApiError> {
        if !answer.allow {
            return self
                .ask(|reply| Command::Answer(Answer::Refuse, reply))
                .await?;
        }
        if !answer.can_use_full_access {
            let allow = Answer::Allow {
                connection,
                full_access: None,
            };
            return self.ask(|reply| Command::Answer(allow, reply)).await?;
        }
        let asking = self.gate.begin().map_err(|refusal| refusal.error)?;
        let ticket = self
            .ask(|reply| Command::Confirm(Target::Pairing(connection), reply))
            .await??
            .ok_or_else(|| ApiError::internal("full access always needs verifying"))?;
        let confirmed = self
            .check(&asking, &ticket, None)
            .await?
            .ok_or_else(|| ApiError::not_found("pairing request", "requested"))?;
        let allow = Answer::Allow {
            connection,
            full_access: Some(Grant {
                ticket: ticket.id,
                confirmed,
            }),
        };
        self.ask(|reply| Command::Answer(allow, reply)).await?
    }

    /// Turning any switch on has the system verify the person first, once for all of them;
    /// turning one off and renaming ask nothing.
    pub(crate) async fn set_phone(
        &self,
        update: UpdatePairedPhone,
    ) -> Result<PairedPhone, ApiError> {
        let wanted = SwitchChange::of(&update);
        if !wanted.asked_on().is_any() {
            return self
                .ask(|reply| Command::SetPhone(update, None, reply))
                .await?;
        }
        let asking = self.gate.begin().map_err(|refusal| refusal.error)?;
        let target = Target::Raise(update.phone.clone(), wanted);
        let Some(ticket) = self.ask(|reply| Command::Confirm(target, reply)).await?? else {
            drop(asking);
            return self
                .ask(|reply| Command::SetPhone(update, None, reply))
                .await?;
        };
        let confirmed = self
            .check(&asking, &ticket, Some(&update.phone))
            .await?
            .ok_or_else(|| ApiError::not_found("phone", &update.phone))?;
        let grant = Grant {
            ticket: ticket.id,
            confirmed,
        };
        self.ask(|reply| Command::SetPhone(update, Some(grant), reply))
            .await?
    }

    /// Has the system verify the person for `ticket`; `None` when what it was for ended first.
    /// A refusal is recorded, for `phone` when it names a paired one.
    async fn check(
        &self,
        asking: &Asking<'_>,
        ticket: &Ticket,
        phone: Option<&str>,
    ) -> Result<Option<Confirmed>, ApiError> {
        let reason = presence::reason(ticket.purpose, &ticket.name, self.language());
        match asking.confirm(&reason, &ticket.ended).await {
            Checked::Confirmed(confirmed) => Ok(Some(confirmed)),
            Checked::Ended => Ok(None),
            Checked::Refused(refusal) => {
                tracing::info!(code = %refusal.error.code, "the person was not verified");
                if let Some(entry) = refusal.entry {
                    self.audit(entry, phone.map(str::to_owned)).await;
                }
                Err(refusal.error)
            }
        }
    }

    fn language(&self) -> Language {
        let preference = self.preferences.borrow().language;
        preference.resolve(cm_platform::system_locale().as_deref())
    }
}

fn replaced() -> ApiError {
    ApiError::new(
        ErrorCode::Cancelled,
        "another pairing replaced this one, or it was cancelled",
    )
}
