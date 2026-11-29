//! A phone's switches as the subsystem applies them: from the keychain, which decides, with the
//! database's copy checked against it (`remote::switches`).

use cm_proto::RemoteOutcome;
use cm_remote::api::PhoneCapabilities;

use super::Actor;
use super::link::short_phone;
use crate::remote::audit::Entry;
use crate::remote::secrets::PhoneId;
use crate::remote::switches::{SwitchCopy, Switches};

impl Actor {
    /// What the keychain lets `phone` do; looking only for a phone it does not hold, and no
    /// switch whose ground is off.
    pub(super) fn switches(&self, phone: PhoneId) -> Switches {
        self.pairings()
            .and_then(|pairings| pairings.phones.get(&phone))
            .map_or(Switches::VIEW_ONLY, |keys| keys.switches.grounded())
    }

    pub(super) fn capabilities(&self, phone: PhoneId) -> PhoneCapabilities {
        if !self.rows.contains_key(&phone) {
            return Switches::VIEW_ONLY.capabilities();
        }
        self.switches(phone).capabilities()
    }

    /// The database's copy of each phone's switches may say less than the keychain, when its
    /// write failed, and only says more when something changed it around the daemon: either
    /// way the lower holds, in both, and more is recorded.
    pub(super) async fn reconcile_switches(&mut self) {
        let Some(pairings) = self.pairings() else {
            return;
        };
        let checked: Vec<(PhoneId, Switches, Switches, bool)> = pairings
            .phones
            .iter()
            .filter_map(|(phone, keys)| {
                let row = self.rows.get(phone)?;
                let (lowest, is_tampered) = keys.switches.with_copy(SwitchCopy::of(row));
                Some((*phone, keys.switches, lowest, is_tampered))
            })
            .collect();
        for (phone, kept, lowest, is_tampered) in checked {
            if is_tampered {
                tracing::warn!(phone = %short_phone(phone), "the database claimed more for a phone than the keychain allows");
                self.audit(Entry::SwitchesMismatch, Some(phone), RemoteOutcome::Refused);
            }
            if lowest != kept {
                let lowered = self
                    .change_pairings(|pairings| {
                        if let Some(keys) = pairings.phones.get_mut(&phone) {
                            keys.switches = lowest;
                        }
                    })
                    .await;
                if let Err(error) = lowered {
                    let _ = error.to_api();
                }
            }
            let Some(row) = self.rows.get_mut(&phone) else {
                continue;
            };
            if SwitchCopy::of(row) != lowest.copy() {
                lowest.copy().write(row);
                let row = row.clone();
                if let Err(error) = self.keep.save_phone(row).await {
                    tracing::warn!(code = %error.code, "could not mirror a phone's switches in the database");
                }
            }
        }
    }
}
