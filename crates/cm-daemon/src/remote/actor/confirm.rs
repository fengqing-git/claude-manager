//! Binding the system's verification to the one request it is for. The subsystem hands out a
//! ticket before the dialog shows and takes the answer only with that ticket, for the same QR
//! code, the same pairing request or the same paired phone and switches: an answer can't be used
//! again, nor for another phone, request or switch, and whatever ends the request first closes
//! the dialog.

use cm_proto::{ApiError, ErrorCode, RemoteOutcome};
use tokio_util::sync::CancellationToken;

use super::Actor;
use crate::connection::ConnectionId;
use crate::remote::audit::Entry;
use crate::remote::presence::{Binding, Purpose, Ticket};
use crate::remote::secrets::PhoneId;
use crate::remote::switches::{MissingSwitch, Raised, SwitchChange};

/// What a verification is for.
pub(crate) enum Target {
    /// Showing a new QR code.
    Begin,
    /// Turning on the full access of the phone asking to pair now, from this connection.
    Pairing(ConnectionId),
    /// This change of a paired phone's switches: turning on those of them that are off.
    Raise(String, SwitchChange),
    /// Turning phone remote control on.
    TurnOn,
}

/// A verification bound to turning some of one phone's switches on.
pub(crate) struct RaiseBinding {
    phone: PhoneId,
    /// The phone's device when it was bound: a phone paired again is not the one verified.
    device: String,
    raised: Raised,
    binding: Binding,
}

impl Actor {
    /// A ticket for `target`, replacing any earlier one for it; `None` when there is nothing to
    /// verify: the switches are on already, or phone remote control is.
    pub(super) async fn prepare_confirm(
        &mut self,
        target: Target,
    ) -> Result<Option<Ticket>, ApiError> {
        self.next_ticket += 1;
        let id = self.next_ticket;
        match target {
            Target::Begin => {
                self.check_begin().await?;
                let binding = Binding::new(id);
                let ticket = Ticket {
                    id,
                    name: String::new(),
                    ended: binding.ended(),
                    purpose: Purpose::AddPhone,
                };
                self.begin_binding = Some(binding);
                Ok(Some(ticket))
            }
            Target::Pairing(connection) => {
                self.check_answering_from(connection)?;
                let (ended, name) = self
                    .pairing
                    .as_mut()
                    .and_then(|pairing| pairing.confirm(id))
                    .ok_or_else(|| ApiError::not_found("pairing request", "requested"))?;
                Ok(Some(Ticket {
                    id,
                    name,
                    ended,
                    purpose: Purpose::Raise(Raised::FULL_ACCESS),
                }))
            }
            Target::Raise(phone, wanted) => {
                let (known, row) = self
                    .paired(&phone)
                    .and_then(|known| Some((known, self.rows.get(&known)?)))
                    .ok_or_else(|| ApiError::not_found("phone", &phone))?;
                let current = self.switches(known);
                // Nothing to verify for a switch that could not go on anyway.
                let raised = current
                    .changed(wanted)
                    .map_err(MissingSwitch::to_api)?
                    .raised_from(current);
                if !raised.is_any() {
                    return Ok(None);
                }
                let binding = Binding::new(id);
                let ticket = Ticket {
                    id,
                    name: row.name.clone(),
                    ended: binding.ended(),
                    purpose: Purpose::Raise(raised),
                };
                self.raise_binding = Some(RaiseBinding {
                    phone: known,
                    device: row.device_id.clone(),
                    raised,
                    binding,
                });
                Ok(Some(ticket))
            }
            Target::TurnOn => {
                if self.is_enabled {
                    return Ok(None);
                }
                Ok(Some(Ticket {
                    id,
                    name: String::new(),
                    ended: CancellationToken::new(),
                    purpose: Purpose::TurnOn,
                }))
            }
        }
    }

    /// Only the connection that asked for the QR code may answer the request it took for the
    /// person; any other is refused and recorded.
    pub(super) fn check_answering_from(
        &mut self,
        connection: ConnectionId,
    ) -> Result<(), ApiError> {
        let Some(pairing) = &self.pairing else {
            return Err(ApiError::not_found("pairing request", "requested"));
        };
        if pairing.begun_by() == connection {
            return Ok(());
        }
        tracing::info!("another connection than the one that showed the QR code asked to allow it");
        self.audit(Entry::LocalRefused, None, RemoteOutcome::Refused);
        Err(ApiError::new(
            ErrorCode::InvalidRequest,
            "only the window that showed the QR code may allow its pairing",
        )
        .with_param("reason", "otherConnection"))
    }

    /// Spends the binding for turning `raised` of `phone` on, if `ticket` is its, it covers
    /// them all and the phone is still the device that was verified.
    pub(super) fn take_raise(
        &mut self,
        phone: PhoneId,
        ticket: u64,
        raised: Raised,
    ) -> Result<(), ApiError> {
        let device = self.rows.get(&phone).map(|row| row.device_id.as_str());
        let is_bound = self.raise_binding.as_ref().is_some_and(|bound| {
            bound.phone == phone
                && bound.binding.ticket() == ticket
                && raised.is_within(bound.raised)
                && Some(bound.device.as_str()) == device
        });
        if !is_bound {
            return Err(ApiError::new(
                ErrorCode::Cancelled,
                "the verification was for another request",
            ));
        }
        self.raise_binding = None;
        Ok(())
    }

    /// `phone` went or paired again: a verification for it no longer holds.
    pub(super) fn forget_raise(&mut self, phone: PhoneId) {
        if self
            .raise_binding
            .as_ref()
            .is_some_and(|bound| bound.phone == phone)
        {
            self.raise_binding = None;
        }
    }
}
