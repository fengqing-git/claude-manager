//! What the settings and the menu bar point out about phones: one that signed in to the member
//! with a phone sign-in code, and one removed here that the server did not sign out. Kept in
//! memory only; voiding the pairings clears them.

use cm_proto::{ApiError, MAX_PHONE_NOTICES, PhoneName, PhoneNotice, PhoneNoticeKind};
use cm_remote::DeviceId;
use jiff::Timestamp;

use super::Actor;
use crate::remote::audit::Entry;
use crate::remote::pairing::Pairing;
use crate::remote::relay::frame::DeviceKind;
use crate::remote::short;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Notice {
    pub(crate) device: DeviceId,
    pub(crate) kind: PhoneNoticeKind,
    /// Fitted for showing; `None` when nothing showable was left.
    pub(crate) name: Option<String>,
    pub(crate) at: Timestamp,
}

impl Actor {
    /// The relay's `0x04`: a device signed in to the member with a phone sign-in code.
    pub(super) fn on_new_device(&mut self, device: DeviceId, kind: Option<DeviceKind>, name: &str) {
        // Signing out what a notice names must never reach a computer, this one least of all.
        if kind != Some(DeviceKind::Phone) || self.server.device() == Some(device) {
            return;
        }
        let fitted = cm_remote::fit_text(name, cm_proto::MAX_PHONE_NAME_BYTES);
        tracing::info!(device = %short(device), "a new phone signed in to the membership");
        let notice = Notice {
            device,
            kind: PhoneNoticeKind::NewPhone,
            name: (!fitted.is_empty()).then_some(fitted),
            at: Timestamp::now(),
        };
        // The phone that scans this computer's QR code signs in just before it asks to pair:
        // whether it is news waits until the pairing ends.
        if self.is_pairing_open() {
            self.parked.retain(|parked| parked.device != device);
            self.parked.push(notice);
        } else {
            self.add_notice(notice);
        }
    }

    pub(super) fn is_pairing_open(&self) -> bool {
        self.is_beginning || self.pairing.as_ref().is_some_and(Pairing::is_open)
    }

    /// One notice per device, the newest first.
    pub(super) fn add_notice(&mut self, notice: Notice) {
        self.notices.retain(|known| known.device != notice.device);
        self.notices.push_front(notice);
        self.notices.truncate(MAX_PHONE_NOTICES);
    }

    /// Once no pairing is open, what was parked shows, except the phone that paired here.
    pub(super) fn settle_notices(&mut self) {
        if self.parked.is_empty() || self.is_pairing_open() {
            return;
        }
        for notice in std::mem::take(&mut self.parked) {
            if self.phone_of(notice.device).is_none() {
                self.add_notice(notice);
            }
        }
    }

    pub(super) fn clear_notices(&mut self) {
        self.notices.clear();
        self.parked.clear();
    }

    pub(super) fn notices_view(&self) -> Vec<PhoneNotice> {
        self.notices
            .iter()
            .map(|notice| PhoneNotice {
                device: notice.device.to_string(),
                kind: notice.kind,
                name: notice.name.clone().map(PhoneName::new),
                phone: self.phone_of(notice.device).map(|phone| phone.to_string()),
                at: notice.at,
            })
            .collect()
    }

    fn noticed(&self, device: &str) -> Result<DeviceId, ApiError> {
        DeviceId::parse(device)
            .ok()
            .filter(|parsed| self.notices.iter().any(|notice| notice.device == *parsed))
            .ok_or_else(|| ApiError::not_found("notice", device))
    }

    /// `remote.noticeDismiss`.
    pub(super) fn dismiss_notice(&mut self, device: &str) -> Result<(), ApiError> {
        let device = self.noticed(device)?;
        self.notices.retain(|notice| notice.device != device);
        Ok(())
    }

    /// The first half of `remote.phoneSignOut`: only a device a notice names, removed here
    /// first when it is paired.
    pub(super) async fn prepare_sign_out(&mut self, device: &str) -> Result<DeviceId, ApiError> {
        let device = self.noticed(device)?;
        if let Some(phone) = self.phone_of(device) {
            self.remove(phone, Entry::Removed)
                .await
                .map_err(|error| error.to_api())?;
        }
        Ok(device)
    }

    /// The second half: a device the server signed out needs no notice any more; one it did
    /// not keeps its notice, to try again.
    pub(super) fn finish_sign_out(&mut self, device: DeviceId, is_signed_out: bool) {
        if is_signed_out {
            self.notices.retain(|notice| notice.device != device);
        }
    }

    /// A phone removed with 「手機遺失」 that the server did not sign out.
    pub(super) fn sign_out_failed(&mut self, device: DeviceId, name: String) {
        self.add_notice(Notice {
            device,
            kind: PhoneNoticeKind::SignOutFailed,
            name: Some(name),
            at: Timestamp::now(),
        });
    }
}
