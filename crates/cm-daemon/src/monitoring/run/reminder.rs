//! The renewal reminder inside Claude Code (`docs/monitoring.md`, 「到期提醒」): what a
//! monitored account's status shows as `renewal` is mirrored into its Linux as the file the
//! chat plugin `cm` reads, so people who use Claude in a terminal are reminded too. It is
//! written once each time Linux starts (the disk keeps the last one, which may be stale) and
//! whenever it changes, and removed when the reminder clears. An account that is not
//! monitored is never touched: removing its hook deletes the file with the event file.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::MailboxRenewal;
use jiff::Timestamp;
use serde_json::{Value, json};
use tokio::time::Instant;

use super::{Done, Monitor};

/// How soon a write that failed is tried again.
const RETRY: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(super) struct ReminderLoop {
    accounts: HashMap<InstanceId, Mirror>,
}

/// One account's file as far as the loop knows it.
#[derive(Default)]
struct Mirror {
    /// What its Linux holds, and the start of Linux it was written in.
    written: Option<(Option<Value>, Timestamp)>,
    is_writing: bool,
    /// Not before then, after a write failed.
    retry_at: Option<Instant>,
}

impl ReminderLoop {
    pub(super) fn forget(&mut self, instance: InstanceId) {
        self.accounts.remove(&instance);
    }

    /// Accounts whose failed write is due again.
    pub(super) fn due_again(&self, now: Instant) -> Vec<InstanceId> {
        self.accounts
            .iter()
            .filter(|(_, mirror)| mirror.retry_at.is_some_and(|at| now >= at))
            .map(|(id, _)| *id)
            .collect()
    }
}

/// The file's content: the status's reminder, and the interface language for the plugin's
/// own wording and date when the company gave none.
pub(super) fn reminder_file(renewal: &MailboxRenewal, language: &str) -> Value {
    json!({
        "v": 1,
        "email": renewal.email,
        "expiresAt": renewal.expires_at.to_string(),
        "expired": renewal.expired,
        "daysLeft": renewal.days_left,
        "intervalMinutes": renewal.interval_minutes,
        "title": renewal.title,
        "body": renewal.body,
        "language": language,
    })
}

impl Monitor {
    /// Brings the account's file in line with its status, while its Linux runs.
    pub(super) fn mirror_reminder(&mut self, id: InstanceId) {
        let Some(live) = self
            .accounts
            .get(&id)
            .filter(|_| self.saved.accounts.contains_key(&id))
        else {
            self.reminders.forget(id);
            return;
        };
        let Some(since) = live.running_since.filter(|_| self.is_running(id)) else {
            return;
        };
        let wanted = live
            .renewal
            .as_ref()
            .map(|renewal| reminder_file(renewal, self.daemon.language().as_str()));
        let turn = Arc::clone(&live.turn);
        let mirror = self.reminders.accounts.entry(id).or_default();
        let is_current = mirror
            .written
            .as_ref()
            .is_some_and(|(written, at)| *at == since && *written == wanted);
        let is_waiting = mirror.retry_at.is_some_and(|at| Instant::now() < at);
        if is_current || mirror.is_writing || is_waiting {
            return;
        }
        let Some(account) = self
            .daemon
            .instances
            .get(id)
            .and_then(|handle| handle.account().cloned())
        else {
            return;
        };
        mirror.is_writing = true;
        mirror.retry_at = None;
        let done = self.done.clone();
        tokio::spawn(async move {
            // Never alongside a check, install or removal of the hook's files.
            let _turn = turn.lock().await;
            let result = account.set_renewal_reminder(wanted.as_ref()).await;
            if let Err(error) = &result {
                tracing::debug!(instance = %id, code = %error.code, "could not write the renewal reminder in Linux");
            }
            let _ = done.send(Done::Reminded {
                instance: id,
                written: result.is_ok().then_some((wanted, since)),
            });
        });
    }

    /// A write ended: what Linux now holds, or `None` when it failed.
    pub(super) fn reminded(&mut self, id: InstanceId, written: Option<(Option<Value>, Timestamp)>) {
        let Some(mirror) = self.reminders.accounts.get_mut(&id) else {
            return;
        };
        mirror.is_writing = false;
        match written {
            Some(written) => mirror.written = Some(written),
            None => mirror.retry_at = Some(Instant::now() + RETRY),
        }
        // The reminder may have changed meanwhile.
        self.mirror_reminder(id);
    }

    /// Tries failed writes again once they are due.
    pub(super) fn retry_reminders(&mut self) {
        for id in self.reminders.due_again(Instant::now()) {
            if let Some(mirror) = self.reminders.accounts.get_mut(&id) {
                mirror.retry_at = None;
            }
            self.mirror_reminder(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_carries_the_status_and_the_interface_language() {
        let mut renewal = MailboxRenewal {
            email: "seat@example.com".into(),
            expires_at: "2026-11-21T00:00:00Z".parse().unwrap(),
            expired: false,
            days_left: 2,
            interval_minutes: 30,
            title: Some("即將到期".into()),
            body: Some("{email} 將於 {date} 到期（剩 {days} 天）".into()),
        };
        assert_eq!(
            reminder_file(&renewal, "zh-TW"),
            json!({
                "v": 1,
                "email": "seat@example.com",
                "expiresAt": "2026-11-21T00:00:00Z",
                "expired": false,
                "daysLeft": 2,
                "intervalMinutes": 30,
                "title": "即將到期",
                "body": "{email} 將於 {date} 到期（剩 {days} 天）",
                "language": "zh-TW",
            })
        );
        renewal.title = None;
        renewal.body = None;
        renewal.expired = true;
        let file = reminder_file(&renewal, "en");
        assert_eq!(file["title"], Value::Null, "the plugin's own wording then");
        assert_eq!(file["expired"], true);
    }
}
