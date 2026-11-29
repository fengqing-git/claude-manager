//! Removing from the member the phones that signed in with this computer's QR code and never
//! paired (`remote::removals`): queued when a pairing ends, kept in the database, tried one at a
//! time while no pairing is open, again after a pause while the server can't take it.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::{ErrorCode, RemoteOutcome};
use cm_remote::DeviceId;
use cm_store::RemoteRemovalRecord;
use jiff::Timestamp;
use tokio::time::Instant;

use super::{Actor, Internal};
use crate::remote::audit::Entry;
use crate::remote::removals::{Outcome, Pending, Removals};
use crate::remote::server::{MAX_LISTED_DEVICES, MemberServer};
use crate::remote::short;

impl Actor {
    /// `device` asked to pair with a QR code it signed in with and did not pair: the server is
    /// asked to remove it. Never a phone paired here, nor this computer.
    pub(super) async fn unpaired(&mut self, device: DeviceId) {
        if self.phone_of(device).is_some() || self.server.device() == Some(device) {
            return;
        }
        let Some(Some(user)) = self.member.user.clone() else {
            return;
        };
        // What the notice would offer to do happens by itself.
        self.notices.retain(|notice| notice.device != device);
        self.parked.retain(|notice| notice.device != device);
        if !self.removals.add(device, &user, Instant::now()) {
            return;
        }
        tracing::info!(device = %short(device), "a phone that did not pair goes from the membership");
        let record = RemoteRemovalRecord {
            device_id: device.to_string(),
            user_id: user,
            added_at: Timestamp::now(),
            attempts: 0,
        };
        match self.keep.add_removal(record).await {
            Ok(true) => {}
            Ok(false) => tracing::warn!("too many phone removals wait; this one is kept in memory"),
            Err(error) => {
                tracing::warn!(code = %error.code, "could not keep a phone removal; it is kept in memory");
            }
        }
    }

    /// `device` paired here after all: it stays in the member.
    pub(super) async fn forget_removal(&mut self, device: DeviceId) {
        if self.removals.forget(device) {
            self.keep.delete_removal(device.to_string()).await;
        }
    }

    /// The removals kept from before, for the member signed in now.
    pub(super) async fn load_removals(&mut self) {
        let records = match self.keep.removals().await {
            Ok(records) => records,
            Err(error) => {
                tracing::warn!(code = %error.code, "could not read the phone removals");
                return;
            }
        };
        let now = Instant::now();
        let pending = records
            .into_iter()
            .filter_map(|record| {
                Some(Pending {
                    device: DeviceId::parse(&record.device_id).ok()?,
                    user: record.user_id,
                    attempts: record.attempts,
                    next: now,
                })
            })
            .collect();
        self.removals = Removals::restore(pending);
        self.retain_removals().await;
    }

    /// Only the member signed in now has phones to remove; while it is not known yet, nothing
    /// goes.
    pub(super) async fn retain_removals(&mut self) {
        let user = match &self.member.user {
            None => None,
            Some(None) => return,
            Some(Some(user)) => Some(user.clone()),
        };
        if self.removals.retain_user(user.as_deref()).is_empty() {
            return;
        }
        self.keep.retain_removals(user).await;
    }

    /// Every pairing ended: nothing is left to remove.
    pub(super) async fn clear_removals(&mut self) {
        self.removals = Removals::default();
        self.keep.retain_removals(None).await;
    }

    /// When the next try is due; none while a pairing is open, whose own phone may be one of
    /// them, signing in again.
    pub(super) fn removals_deadline(&self) -> Option<Instant> {
        if self.is_pairing_open() || !self.member.is_signed_in() {
            return None;
        }
        self.removals.next_deadline()
    }

    pub(super) async fn tick_removals(&mut self, now: Instant) {
        if self.removals_deadline().is_none_or(|due| due > now) {
            return;
        }
        let Some(device) = self.removals.start_due(now) else {
            return;
        };
        if self.phone_of(device).is_some() {
            self.removals.finish(device, Outcome::NotAPhone, now);
            self.keep.delete_removal(device.to_string()).await;
            return;
        }
        let server = Arc::clone(&self.server);
        let internal = self.internal.clone();
        tokio::spawn(async move {
            let outcome = remove(&*server, device).await;
            let _ = internal.send(Internal::Removed { device, outcome });
        });
    }

    pub(super) async fn on_removed(&mut self, device: DeviceId, outcome: Outcome) {
        match self.removals.finish(device, outcome, Instant::now()) {
            None => {
                self.keep.delete_removal(device.to_string()).await;
                match outcome {
                    Outcome::Removed => {
                        tracing::info!(device = %short(device), "a phone that did not pair left the membership");
                        self.audit(Entry::UnpairedSignedOut, None, RemoteOutcome::Succeeded);
                    }
                    Outcome::NotAPhone => {
                        tracing::warn!(device = %short(device), "a device that asked to pair is no phone; it stays");
                    }
                    Outcome::Failed { .. } => {}
                }
            }
            Some(attempts) => {
                tracing::info!(device = %short(device), attempts, "could not remove a phone that did not pair; trying again later");
                self.keep
                    .set_removal_attempts(device.to_string(), attempts)
                    .await;
            }
        }
    }
}

/// One try: the server's list says whether it is still there and a phone, then it goes.
async fn remove(server: &dyn MemberServer, device: DeviceId) -> Outcome {
    let devices = match server.devices().await {
        Ok(devices) => devices,
        Err(error) => return failed(&error),
    };
    let listed = devices
        .iter()
        .find(|listed| DeviceId::parse(&listed.id).ok() == Some(device));
    match listed {
        None if devices.len() < MAX_LISTED_DEVICES => return Outcome::Removed,
        Some(listed) if listed.kind.as_deref().is_some_and(|kind| kind != "phone") => {
            return Outcome::NotAPhone;
        }
        _ => {}
    }
    match server.remove_device(device).await {
        Ok(()) => Outcome::Removed,
        Err(error) if error.code == ErrorCode::NotFound => Outcome::Removed,
        Err(error) => failed(&error),
    }
}

fn failed(error: &cm_proto::ApiError) -> Outcome {
    let wait = error
        .param("retryAfter")
        .and_then(|seconds| seconds.parse().ok())
        .map(Duration::from_secs);
    Outcome::Failed { wait }
}
