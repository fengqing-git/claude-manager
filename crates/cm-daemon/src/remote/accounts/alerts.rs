//! When the phones hear that an account reached a usage limit, and that it is back: once each,
//! per account and window, across restarts (the database keeps what was told). A limit is
//! reached while a current reading of its window says so; it is back once no current reading
//! does, because the window reset or a later reading has room. A limit first heard of long after
//! it was read is kept without a notification, so that its end is still told.

use std::collections::BTreeMap;

use cm_model::InstanceId;
use cm_remote::api::{QuotaSpan, is_quota_kind};
use cm_store::QuotaAlertRecord;
use jiff::{SignedDuration, Timestamp};

use crate::team::UsageWindow;

/// A reached limit read longer ago than this is not news any more.
const FRESH: SignedDuration = SignedDuration::from_hours(1);

/// What the phones are told about one account's window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct QuotaAlert {
    pub(crate) account: InstanceId,
    /// The account's name, as the notification's title.
    pub(crate) name: String,
    /// Claude Code's name for the window.
    pub(crate) kind: String,
    pub(crate) event: AlertEvent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AlertEvent {
    /// Reached, until then.
    Reached {
        until: Timestamp,
    },
    Restored,
}

/// What was told, by account and window.
#[derive(Debug, Default)]
pub(super) struct Alerts {
    told: BTreeMap<(InstanceId, String), QuotaAlertRecord>,
}

/// What one look at an account's windows came to: the records to keep, and what to tell.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Outcome {
    pub(super) records: Vec<QuotaAlertRecord>,
    pub(super) alerts: Vec<QuotaAlert>,
}

impl Alerts {
    pub(super) fn load(records: Vec<QuotaAlertRecord>) -> Self {
        Self {
            told: records
                .into_iter()
                .map(|record| ((record.instance, record.kind.clone()), record))
                .collect(),
        }
    }

    pub(super) fn forget(&mut self, account: InstanceId) {
        self.told.retain(|(told, _), _| *told != account);
    }

    /// The accounts with a limit told and not yet back.
    pub(super) fn open(&self) -> Vec<InstanceId> {
        let mut open: Vec<InstanceId> = self
            .told
            .values()
            .filter(|record| record.restored_at.is_none())
            .map(|record| record.instance)
            .collect();
        open.dedup();
        open
    }

    /// What `windows`, the account's current usage, mean now against what was told. The
    /// caller keeps the records before it tells anyone: a crash in between loses a notification
    /// rather than repeating one.
    pub(super) fn observe(
        &mut self,
        account: InstanceId,
        name: &str,
        windows: &[UsageWindow],
        now: Timestamp,
    ) -> Outcome {
        let mut outcome = Outcome::default();
        let limited: Vec<&UsageWindow> = windows
            .iter()
            .filter(|window| window.is_limited && is_alerted(&window.kind))
            .collect();
        for window in &limited {
            let key = (account, window.kind.clone());
            let until = Some(window.limited_until);
            match self.told.get_mut(&key) {
                Some(record) if record.restored_at.is_none() => {
                    if record.until != until {
                        record.until = until;
                        outcome.records.push(record.clone());
                    }
                }
                _ => {
                    let record = QuotaAlertRecord {
                        instance: account,
                        kind: window.kind.clone(),
                        reached_at: now,
                        until,
                        restored_at: None,
                    };
                    if window.observed_at + FRESH >= now {
                        outcome.alerts.push(QuotaAlert {
                            account,
                            name: name.to_owned(),
                            kind: window.kind.clone(),
                            event: AlertEvent::Reached {
                                until: window.limited_until,
                            },
                        });
                    }
                    outcome.records.push(record.clone());
                    self.told.insert(key, record);
                }
            }
        }
        for ((told, kind), record) in &mut self.told {
            let is_still = limited.iter().any(|window| window.kind == *kind);
            if *told != account || record.restored_at.is_some() || is_still {
                continue;
            }
            record.restored_at = Some(now);
            outcome.records.push(record.clone());
            outcome.alerts.push(QuotaAlert {
                account,
                name: name.to_owned(),
                kind: kind.clone(),
                event: AlertEvent::Restored,
            });
        }
        outcome
    }
}

/// Windows the phones hear of: the subscription's, by Claude Code's plain names.
fn is_alerted(kind: &str) -> bool {
    is_quota_kind(kind) && QuotaSpan::of_kind(kind) != QuotaSpan::Unknown
}

#[cfg(test)]
#[path = "alerts_tests.rs"]
mod tests;
