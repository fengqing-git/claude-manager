//! The mailboxes due for renewal in the answer to `POST /v1/monitoring/events`
//! (`docs/monitoring.md`, 「到期提醒」): for each seat this client listed in `present` whose
//! mailbox expires within the company's lead days or has expired, when and how many days are
//! left, and the company's reminder. The server decides, so this computer's clock plays no
//! part. A seat the answer leaves out is no longer due (it was renewed); an answer whose
//! `renewals` can't be read changes nothing, and a malformed entry never spoils the rest.

use std::collections::BTreeMap;

use cm_proto::MailboxRenewal;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use super::list;

/// No more than the seats a request lists in `present`.
const MAX_ENTRIES: usize = 200;
const MAX_EMAIL: usize = 320;
/// About a century either way; anything further is not a real expiry.
const MAX_DAYS: i64 = 36_500;
const DEFAULT_INTERVAL_MINUTES: u32 = 30;
const INTERVAL_MINUTES: std::ops::RangeInclusive<u32> = 5..=1440;
/// Characters kept of the company's wording; the backend's own limits are lower.
const MAX_TITLE: usize = 200;
const MAX_BODY: usize = 2000;

/// What the server last said about a seat's mailbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Due {
    pub(crate) expires_at: Timestamp,
    pub(crate) expired: bool,
    pub(crate) days_left: i32,
}

/// The company's reminder: how often it shows, and its wording before and after expiry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Reminder {
    pub(crate) interval_minutes: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) expired_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) expired_body: Option<String>,
}

impl Default for Reminder {
    fn default() -> Self {
        Self {
            interval_minutes: DEFAULT_INTERVAL_MINUTES,
            title: None,
            body: None,
            expired_title: None,
            expired_body: None,
        }
    }
}

/// An answer's renewals: the seats due, by normalized address, and the reminder.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Renewals {
    pub(crate) seats: BTreeMap<String, Due>,
    pub(crate) reminder: Option<Reminder>,
}

/// What the status shows for `email` due as `due`, worded by `reminder` (or the App's own).
pub(crate) fn status(email: &str, due: &Due, reminder: Option<&Reminder>) -> MailboxRenewal {
    let fallback = Reminder::default();
    let reminder = reminder.unwrap_or(&fallback);
    let (title, body) = if due.expired {
        (&reminder.expired_title, &reminder.expired_body)
    } else {
        (&reminder.title, &reminder.body)
    };
    MailboxRenewal {
        email: email.to_owned(),
        expires_at: due.expires_at,
        expired: due.expired,
        days_left: due.days_left,
        interval_minutes: reminder.interval_minutes,
        title: title.clone(),
        body: body.clone(),
    }
}

#[derive(Deserialize)]
struct Envelope<'a> {
    #[serde(default, borrow)]
    renewals: Option<&'a RawValue>,
    #[serde(default, borrow)]
    reminder: Option<&'a RawValue>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireEntry {
    email: String,
    expires_at: Timestamp,
    expired: bool,
    days_left: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireReminder {
    #[serde(default)]
    interval_minutes: Option<i64>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    expired_title: Option<String>,
    #[serde(default)]
    expired_body: Option<String>,
}

/// The renewals in an answer: none due when it has none (an older server, or nothing to
/// renew); `None` when they are there but can't be read, so what was known stays.
pub(crate) fn renewals(answer: &[u8]) -> Option<Renewals> {
    let envelope = serde_json::from_slice::<Envelope>(answer).ok()?;
    let Some(raw) = envelope.renewals.filter(|raw| raw.get() != "null") else {
        return Some(Renewals::default());
    };
    let entries = match serde_json::from_str::<Vec<&RawValue>>(raw.get()) {
        Ok(entries) if entries.len() <= MAX_ENTRIES => entries,
        _ => {
            tracing::warn!("the server's mailbox renewals were not understood");
            return None;
        }
    };
    let mut seats = BTreeMap::new();
    let mut is_any_left_out = false;
    for entry in entries {
        match serde_json::from_str::<WireEntry>(entry.get())
            .ok()
            .and_then(due)
        {
            Some((email, due)) => {
                seats.entry(email).or_insert(due);
            }
            None => is_any_left_out = true,
        }
    }
    if is_any_left_out {
        tracing::warn!("left out a mailbox renewal whose details are invalid");
    }
    let reminder = envelope
        .reminder
        .and_then(|raw| serde_json::from_str::<WireReminder>(raw.get()).ok())
        .map(reminder);
    Some(Renewals { seats, reminder })
}

fn due(entry: WireEntry) -> Option<(String, Due)> {
    let email = list::normalize(&entry.email);
    let is_valid =
        !email.is_empty() && email.len() <= MAX_EMAIL && entry.days_left.abs() <= MAX_DAYS;
    if !is_valid {
        return None;
    }
    let due = Due {
        expires_at: entry.expires_at,
        expired: entry.expired,
        days_left: i32::try_from(entry.days_left).ok()?,
    };
    Some((email, due))
}

fn reminder(wire: WireReminder) -> Reminder {
    let interval_minutes = wire
        .interval_minutes
        .and_then(|minutes| u32::try_from(minutes).ok())
        .map_or(DEFAULT_INTERVAL_MINUTES, |minutes| {
            minutes.clamp(*INTERVAL_MINUTES.start(), *INTERVAL_MINUTES.end())
        });
    Reminder {
        interval_minutes,
        title: text(wire.title, MAX_TITLE),
        body: text(wire.body, MAX_BODY),
        expired_title: text(wire.expired_title, MAX_TITLE),
        expired_body: text(wire.expired_body, MAX_BODY),
    }
}

/// The company's wording without control characters other than line breaks, nor the
/// invisible ones that reorder or hide text, at most `most` characters; nothing when that
/// leaves nothing.
fn text(wording: Option<String>, most: usize) -> Option<String> {
    let kept: String = wording?
        .chars()
        .filter(|&character| character == '\n' || !is_refused(character))
        .take(most)
        .collect();
    let kept = kept.trim();
    (!kept.is_empty()).then(|| kept.to_owned())
}

fn is_refused(character: char) -> bool {
    matches!(
        character,
        '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}'
    ) || character.is_control()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn read(answer: &serde_json::Value) -> Option<Renewals> {
        renewals(answer.to_string().as_bytes())
    }

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    #[test]
    fn reads_the_seats_due_and_the_reminder() {
        let found = read(&json!({
            "accepted": 0,
            "dropped": 0,
            "renewals": [
                {"email": " Seat@Example.com", "expiresAt": "2026-11-21T00:00:00Z",
                 "expired": false, "daysLeft": 2},
                {"email": "old@example.com", "expiresAt": "2026-11-10T08:00:00+08:00",
                 "expired": true, "daysLeft": -8},
            ],
            "reminder": {
                "intervalMinutes": 45,
                "title": "账号即将到期",
                "body": "{email} 将于 {date} 到期（剩 {days} 天）。",
                "expiredTitle": "账号已到期",
                "expiredBody": "{email} 已于 {date} 到期。",
            },
        }))
        .unwrap();
        assert_eq!(
            found.seats["seat@example.com"],
            Due {
                expires_at: at("2026-11-21T00:00:00Z"),
                expired: false,
                days_left: 2
            }
        );
        let old = &found.seats["old@example.com"];
        assert_eq!(old.expires_at, at("2026-11-10T00:00:00Z"));
        assert!(old.expired);
        let reminder = found.reminder.unwrap();
        assert_eq!(reminder.interval_minutes, 45);
        assert_eq!(
            reminder.body.as_deref(),
            Some("{email} 将于 {date} 到期（剩 {days} 天）。"),
            "placeholders stay for the App"
        );
        assert_eq!(reminder.expired_title.as_deref(), Some("账号已到期"));
    }

    #[test]
    fn an_answer_without_renewals_has_none_due() {
        for answer in [
            json!({"accepted": 1, "dropped": 0}),
            json!({"accepted": 1, "dropped": 0, "renewals": null}),
            json!({"renewals": [], "reminder": {"intervalMinutes": 30}}),
        ] {
            let found = read(&answer).unwrap();
            assert!(found.seats.is_empty(), "{answer}");
        }
    }

    #[test]
    fn renewals_that_cannot_be_read_change_nothing() {
        assert_eq!(read(&json!({"renewals": {"email": "a@example.com"}})), None);
        assert_eq!(read(&json!({"renewals": "soon"})), None);
        let many: Vec<_> = (0..=MAX_ENTRIES)
            .map(|index| {
                json!({"email": format!("{index}@example.com"), "expiresAt": "2026-11-21T00:00:00Z",
                       "expired": false, "daysLeft": 1})
            })
            .collect();
        assert_eq!(read(&json!({ "renewals": many })), None);
        assert_eq!(renewals(b"not json"), None);
    }

    #[test]
    fn invalid_entries_are_left_out_alone() {
        let found = read(&json!({"renewals": [
            {"email": "", "expiresAt": "2026-11-21T00:00:00Z", "expired": false, "daysLeft": 1},
            {"email": "x".repeat(400), "expiresAt": "2026-11-21T00:00:00Z", "expired": false,
             "daysLeft": 1},
            {"email": "a@example.com", "expiresAt": "tomorrow", "expired": false, "daysLeft": 1},
            {"email": "a@example.com", "expiresAt": "2026-11-21T00:00:00Z", "daysLeft": 1},
            {"email": "a@example.com", "expiresAt": "2026-11-21T00:00:00Z", "expired": false,
             "daysLeft": 1.5},
            {"email": "a@example.com", "expiresAt": "2026-11-21T00:00:00Z", "expired": false,
             "daysLeft": 9_999_999},
            "not an entry",
            {"email": "b@example.com", "expiresAt": "2026-11-21T00:00:00Z", "expired": false,
             "daysLeft": 3},
            {"email": "B@example.com", "expiresAt": "2026-12-21T00:00:00Z", "expired": false,
             "daysLeft": 33},
        ]}))
        .unwrap();
        assert_eq!(found.seats.len(), 1);
        assert_eq!(
            found.seats["b@example.com"].days_left, 3,
            "the first one counts"
        );
    }

    #[test]
    fn the_reminder_is_kept_within_bounds() {
        let entry = json!({"email": "a@example.com", "expiresAt": "2026-11-21T00:00:00Z",
                           "expired": false, "daysLeft": 1});
        let reminder = |reminder: serde_json::Value| {
            read(&json!({"renewals": [entry.clone()], "reminder": reminder}))
                .unwrap()
                .reminder
        };
        assert_eq!(
            reminder(json!({"intervalMinutes": 1}))
                .unwrap()
                .interval_minutes,
            5
        );
        assert_eq!(
            reminder(json!({"intervalMinutes": 100_000}))
                .unwrap()
                .interval_minutes,
            1440
        );
        assert_eq!(
            reminder(json!({"intervalMinutes": -3}))
                .unwrap()
                .interval_minutes,
            30
        );
        assert_eq!(reminder(json!({})).unwrap(), Reminder::default());
        let worded = reminder(json!({
            "title": "  \u{7}Due\u{1b}[31m\u{202E}  ",
            "body": format!("line one\nline two{}", "x".repeat(MAX_BODY)),
            "expiredTitle": "   ",
        }))
        .unwrap();
        assert_eq!(worded.title.as_deref(), Some("Due[31m"));
        let body = worded.body.unwrap();
        assert!(body.starts_with("line one\nline two"));
        assert_eq!(body.chars().count(), MAX_BODY);
        assert_eq!(worded.expired_title, None);
        assert_eq!(reminder(json!("not a reminder")), None);
    }

    #[test]
    fn the_status_takes_the_wording_for_its_state() {
        let reminder = Reminder {
            interval_minutes: 60,
            title: Some("Expiring".into()),
            body: Some("{email} expires on {date}".into()),
            expired_title: Some("Expired".into()),
            expired_body: None,
        };
        let mut due = Due {
            expires_at: at("2026-11-21T00:00:00Z"),
            expired: false,
            days_left: 2,
        };
        let shown = status("seat@example.com", &due, Some(&reminder));
        assert_eq!(
            serde_json::to_value(&shown).unwrap(),
            json!({"email": "seat@example.com", "expiresAt": "2026-11-21T00:00:00Z",
                   "expired": false, "daysLeft": 2, "intervalMinutes": 60,
                   "title": "Expiring", "body": "{email} expires on {date}"})
        );
        due.expired = true;
        due.days_left = 0;
        let shown = status("seat@example.com", &due, Some(&reminder));
        assert_eq!(
            (shown.title.as_deref(), shown.body.as_deref()),
            (Some("Expired"), None)
        );
        let plain = status("seat@example.com", &due, None);
        assert_eq!(plain.interval_minutes, DEFAULT_INTERVAL_MINUTES);
        assert_eq!((plain.title, plain.body), (None, None));
    }
}
