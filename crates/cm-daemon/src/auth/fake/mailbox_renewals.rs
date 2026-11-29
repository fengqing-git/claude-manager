//! Mailboxes due for renewal (`docs/monitoring.md`, 「到期提醒」), as the backend serves them:
//! to Apps from [`RENEWAL_FLOOR`] on, the answer to `POST /v1/monitoring/events` has
//! `renewals`, sorted by address, for each seat in `present` that is listed, bound to the
//! caller and expires within the lead days or has expired, and with it the `reminder`; both
//! are left out when nothing is due. Days are counted by the fake's clock.

use std::collections::HashMap;

use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

use super::session::Caller;
use super::state::{State, normalize_email};
use crate::update::version::Version;

/// The first App version the server tells about renewals.
pub(super) const RENEWAL_FLOOR: &str = "0.1.35";
const DAY_SECONDS: i64 = 86_400;

pub(super) struct MailboxRenewals {
    /// When each mailbox expires, by address.
    expiries: HashMap<String, Timestamp>,
    lead_days: i64,
    /// What the answer's `reminder` holds, already in the caller's language.
    reminder: Value,
    floor: String,
}

impl Default for MailboxRenewals {
    fn default() -> Self {
        Self {
            expiries: HashMap::new(),
            lead_days: 3,
            reminder: json!({
                "intervalMinutes": 30,
                "title": "Account expiring soon",
                "body": "{email} expires on {date} ({days} days left). Contact your company's finance team to renew it.",
                "expiredTitle": "Account expired",
                "expiredBody": "{email} expired on {date}. Contact your company's finance team to renew it soon.",
            }),
            floor: RENEWAL_FLOOR.to_owned(),
        }
    }
}

/// `renewals` and `reminder` for an answer to a report with `present`, from an App of
/// `version`; `None` when there is nothing to say.
pub(super) fn due(
    state: &State,
    caller: &Caller,
    present: &[String],
    version: Option<&str>,
) -> Option<(Value, Value)> {
    let monitoring = &state.monitoring;
    let renewals = &monitoring.renewals;
    let floor = Version::parse(&renewals.floor)?;
    if version
        .and_then(Version::parse)
        .is_none_or(|version| version < floor)
    {
        return None;
    }
    let now = state.now();
    let mut seats: Vec<String> = present
        .iter()
        .map(|email| normalize_email(email))
        .filter(|email| {
            monitoring.mailboxes.contains(email)
                && monitoring.bound.get(email) == Some(&caller.user_id)
        })
        .collect();
    seats.sort();
    seats.dedup();
    let entries: Vec<Value> = seats
        .into_iter()
        .filter_map(|email| {
            let expires_at = *renewals.expiries.get(&email)?;
            let left = expires_at.duration_since(now);
            if left > SignedDuration::from_hours(renewals.lead_days * 24) {
                return None;
            }
            Some(json!({
                "email": email,
                "expiresAt": expires_at.to_string(),
                "expired": left <= SignedDuration::ZERO,
                "daysLeft": left.as_secs().div_euclid(DAY_SECONDS),
            }))
        })
        .collect();
    (!entries.is_empty()).then(|| (Value::Array(entries), renewals.reminder.clone()))
}

impl super::FakeAccountServer {
    /// The admin sets when the mailbox expires, or that it never does.
    pub fn set_mailbox_expiry(&self, email: &str, expires_at: Option<Timestamp>) {
        let expiries = &mut self.lock().monitoring.renewals.expiries;
        match expires_at {
            Some(at) => expiries.insert(normalize_email(email), at),
            None => expiries.remove(&normalize_email(email)),
        };
    }

    /// The reminder the answers carry, as `{intervalMinutes, title, body, expiredTitle,
    /// expiredBody}`.
    pub fn set_mailbox_reminder(&self, reminder: Value) {
        self.lock().monitoring.renewals.reminder = reminder;
    }

    /// The first App version told about renewals (the backend's is [`RENEWAL_FLOOR`]).
    pub fn set_mailbox_renewal_floor(&self, version: &str) {
        version.clone_into(&mut self.lock().monitoring.renewals.floor);
    }
}
