//! What monitoring keeps across restarts, in `<data>/monitoring/`:
//!
//! - `state.json`, sealed with the sign-in's state key: each monitored account's seat
//!   address, whether its Linux was last reported up, whether its hook was installed (and
//!   which version of it), the events not yet sent (at most [`MAX_OUTBOX`], none older than
//!   [`MAX_AGE`]), the usage readings not yet sent (at most [`MAX_READINGS`], as old),
//!   when each account's last event happened, the seats whose mailbox the server last said
//!   is due for renewal, with the company's reminder, and each account's last Claude sign-in
//!   (`crate::seat_copies`). It goes with the sign-in; another sign-in can't open it. The
//!   seats this user may not copy are kept in the database instead, past a sign-out.
//! - `cleanup.json`: accounts whose Linux may still hold the hook, by id only, so it is
//!   removed at their next start even after a sign-out.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cm_instance::MonitorHooksVersion;
use cm_model::InstanceId;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::event::{WireEvent, WireUsage};
use super::renewals::{Due, Reminder, Renewals};
use crate::auth::{Auth, read_private, write_private};

const DOMAIN: &str = "monitoring";
/// Room for full queues of the largest events and readings, sealed.
const LIMIT: u64 = 32 * 1024 * 1024;
pub(crate) const MAX_OUTBOX: usize = 10_000;
/// About a week of a busy seat's turns, each one reading.
pub(crate) const MAX_READINGS: usize = 5_000;
pub(crate) const MAX_AGE: SignedDuration = SignedDuration::from_hours(7 * 24);

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Saved {
    #[serde(default)]
    pub(crate) accounts: BTreeMap<InstanceId, Seat>,
    /// Accounts that are no seat's but whose Claude Desktop is signed in to one, of which only
    /// its conversations are reported (`run/desktops.rs`); never also in `accounts`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) desktops: BTreeMap<InstanceId, DesktopSeat>,
    #[serde(default)]
    pub(crate) outbox: VecDeque<WireEvent>,
    /// The usage readings not yet sent, oldest first, apart from the events: when there are
    /// too many, the oldest readings go, never an event.
    #[serde(default)]
    pub(crate) usage: VecDeque<WireUsage>,
    /// When each account's last queued event happened, in milliseconds, even once sent.
    #[serde(default)]
    pub(crate) latest: BTreeMap<InstanceId, i64>,
    /// Seats whose mailbox is due for renewal, by address, as the server last said.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) renewals: BTreeMap<String, Due>,
    /// The company's reminder about them; `None` for the App's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) reminder: Option<Reminder>,
    /// The Claude address each account's Linux was last seen signed in with, normalized, so
    /// a stopped account is known not to be copyable after a restart too.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) signed_in: BTreeMap<InstanceId, String>,
}

/// A monitored account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Seat {
    /// The listed address its Linux is signed in to Claude with, normalized.
    pub(crate) email: String,
    #[serde(default)]
    pub(crate) linux: Linux,
    /// The hook was installed in its Linux at least once.
    #[serde(default)]
    pub(crate) has_hook: bool,
    /// The files last installed there, so those of an earlier Claude Manager count as out of
    /// date rather than changed.
    #[serde(default)]
    pub(crate) installed: Option<MonitorHooksVersion>,
}

/// The seat an account's Claude Desktop is signed in to, where the account itself is none's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DesktopSeat {
    /// The listed address, normalized.
    pub(crate) email: String,
    /// As for a [`Seat`].
    #[serde(default)]
    pub(crate) has_hook: bool,
    #[serde(default)]
    pub(crate) installed: Option<MonitorHooksVersion>,
}

/// What was last reported about the account's Linux.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub(crate) enum Linux {
    #[default]
    Down,
    Up,
    /// The failure that began at `since`.
    Failed {
        since: Timestamp,
    },
}

impl Saved {
    /// Queues `event`, dropping the oldest beyond the cap. Its time, to the millisecond as
    /// sent, comes after its account's previous event (1 ms after, if need be), so receivers
    /// that sort by time see an account's events in the order they were reported.
    pub(crate) fn push(&mut self, mut event: WireEvent) {
        let own = event.occurred_at.as_millisecond();
        let at = self
            .latest
            .get(&event.account)
            .map_or(own, |&last| own.max(last.saturating_add(1)));
        self.latest.insert(event.account, at);
        event.occurred_at = Timestamp::from_millisecond(at).unwrap_or(event.occurred_at);
        self.outbox.push_back(event);
        while self.outbox.len() > MAX_OUTBOX {
            self.outbox.pop_front();
        }
    }

    /// Queues a usage reading, dropping the oldest readings beyond their cap.
    pub(crate) fn push_usage(&mut self, usage: WireUsage) {
        self.usage.push_back(usage);
        while self.usage.len() > MAX_READINGS {
            self.usage.pop_front();
        }
    }

    /// Drops events and readings the server would refuse as too old; whether any went.
    pub(crate) fn prune(&mut self, now: Timestamp) -> bool {
        let oldest = now - MAX_AGE;
        let before = (self.outbox.len(), self.usage.len());
        self.outbox.retain(|event| event.occurred_at >= oldest);
        self.usage.retain(|usage| usage.at >= oldest);
        before != (self.outbox.len(), self.usage.len())
    }

    /// The server has the events `ids` and the readings `usage`.
    pub(crate) fn remove_sent(&mut self, ids: &[Uuid], usage: &[Uuid]) {
        let sent: std::collections::HashSet<&Uuid> = ids.iter().chain(usage).collect();
        self.outbox.retain(|event| !sent.contains(&event.id));
        self.usage.retain(|usage| !sent.contains(&usage.id));
    }

    /// Drops what waits for seats the list no longer has; whether anything went.
    pub(crate) fn keep_listed(&mut self, is_listed: impl Fn(&str) -> bool) -> bool {
        let before = (self.outbox.len(), self.usage.len());
        self.outbox.retain(|event| is_listed(&event.email));
        self.usage.retain(|usage| is_listed(&usage.email));
        before != (self.outbox.len(), self.usage.len())
    }

    /// Whether anything waits to be sent: events, and readings when `with_usage`.
    pub(crate) fn is_waiting(&self, with_usage: bool) -> bool {
        !self.outbox.is_empty() || (with_usage && !self.usage.is_empty())
    }

    /// What is known of the hook in a reported account's Linux: whether it was ever installed,
    /// and which version of it.
    pub(crate) fn hook(
        &mut self,
        id: InstanceId,
    ) -> Option<(&mut bool, &mut Option<MonitorHooksVersion>)> {
        match self.accounts.get_mut(&id) {
            Some(seat) => Some((&mut seat.has_hook, &mut seat.installed)),
            None => self
                .desktops
                .get_mut(&id)
                .map(|seat| (&mut seat.has_hook, &mut seat.installed)),
        }
    }

    /// The account is reported, if only its Claude Desktop's conversations.
    pub(crate) fn is_reported(&self, id: InstanceId) -> bool {
        self.accounts.contains_key(&id) || self.desktops.contains_key(&id)
    }

    /// The seat addresses tracked now, each once.
    pub(crate) fn present(&self) -> Vec<String> {
        let emails: BTreeSet<&String> = self.accounts.values().map(|seat| &seat.email).collect();
        emails.into_iter().cloned().collect()
    }

    /// The answer to a request that listed `present` says which of them are due for renewal:
    /// the others no longer are. Whether anything changed.
    pub(crate) fn renewed(&mut self, present: &[String], answer: Renewals) -> bool {
        let before = (self.renewals.clone(), self.reminder.clone());
        let mut is_any_due = false;
        for email in present {
            match answer.seats.get(email) {
                Some(due) => {
                    is_any_due = true;
                    self.renewals.insert(email.clone(), due.clone())
                }
                None => self.renewals.remove(email),
            };
        }
        let tracked = self.present();
        self.renewals.retain(|email, _| tracked.contains(email));
        if self.renewals.is_empty() {
            self.reminder = None;
        } else if is_any_due {
            self.reminder = answer.reminder;
        }
        before != (self.renewals.clone(), self.reminder.clone())
    }

    /// No account is signed in to `email` any more; whether it was due.
    pub(crate) fn forget_renewal(&mut self, email: &str) -> bool {
        let was_due = self.renewals.remove(email).is_some();
        if self.renewals.is_empty() {
            self.reminder = None;
        }
        was_due
    }
}

#[derive(Clone)]
pub(crate) struct Files {
    state: PathBuf,
    cleanup: PathBuf,
}

#[derive(Default, Serialize, Deserialize)]
struct Cleanup {
    #[serde(default)]
    accounts: BTreeSet<InstanceId>,
}

impl Files {
    pub(crate) fn new(data: &Path) -> Self {
        let folder = data.join("monitoring");
        Self {
            state: folder.join("state.json"),
            cleanup: folder.join("cleanup.json"),
        }
    }

    /// The saved state, if this sign-in saved one and it is intact; otherwise nothing.
    pub(crate) fn load(&self, auth: &Auth) -> Saved {
        let bytes = match read_private(&self.state, LIMIT) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return Saved::default(),
            Err(error) => {
                tracing::warn!(%error, "could not read the monitoring state");
                return Saved::default();
            }
        };
        let saved = auth
            .unseal(DOMAIN, &bytes)
            .and_then(|body| serde_json::from_slice(&body).ok());
        saved.unwrap_or_else(|| {
            tracing::warn!("the monitoring state was changed, damaged or saved by another sign-in");
            Saved::default()
        })
    }

    pub(crate) fn save(&self, auth: &Auth, saved: &Saved) -> io::Result<()> {
        let body = serde_json::to_vec(saved).map_err(io::Error::other)?;
        let sealed = auth
            .seal(DOMAIN, &body)
            .ok_or_else(|| io::Error::other("nobody is signed in"))?;
        write_private(&self.state, &sealed)
    }

    pub(crate) fn remove_state(&self) {
        if let Err(error) = crate::auth::remove_private(&self.state) {
            tracing::warn!(%error, "could not remove the monitoring state");
        }
    }

    pub(crate) fn load_cleanup(&self) -> BTreeSet<InstanceId> {
        match read_private(&self.cleanup, LIMIT) {
            Ok(Some(bytes)) => serde_json::from_slice::<Cleanup>(&bytes)
                .map(|cleanup| cleanup.accounts)
                .unwrap_or_default(),
            Ok(None) => BTreeSet::new(),
            Err(error) => {
                tracing::warn!(%error, "could not read which accounts still hold the hook");
                BTreeSet::new()
            }
        }
    }

    pub(crate) fn save_cleanup(&self, accounts: &BTreeSet<InstanceId>) -> io::Result<()> {
        if accounts.is_empty() {
            return crate::auth::remove_private(&self.cleanup);
        }
        let cleanup = Cleanup {
            accounts: accounts.clone(),
        };
        let bytes = serde_json::to_vec(&cleanup).map_err(io::Error::other)?;
        write_private(&self.cleanup, &bytes)
    }
}

/// Saves `saved` (and `cleanup`, when given) off the async threads.
pub(crate) async fn store(
    files: Files,
    auth: Arc<Auth>,
    saved: Option<Saved>,
    cleanup: Option<BTreeSet<InstanceId>>,
) {
    let result = tokio::task::spawn_blocking(move || {
        if let Some(saved) = saved
            && let Err(error) = files.save(&auth, &saved)
        {
            tracing::warn!(%error, "could not save the monitoring state");
        }
        if let Some(cleanup) = cleanup
            && let Err(error) = files.save_cleanup(&cleanup)
        {
            tracing::warn!(%error, "could not save which accounts still hold the hook");
        }
    })
    .await;
    if let Err(error) = result {
        tracing::warn!(error = %crate::errors::Chain(&error), "saving the monitoring state was cut short");
    }
}

#[cfg(test)]
mod tests {
    use super::super::event::{self, EventType, Limit, Reading, Report};
    use super::*;

    fn usage_of(account: InstanceId, at: Timestamp) -> WireUsage {
        let reading = Reading {
            session: "s-1".into(),
            at,
            limits: vec![Limit {
                kind: "five_hour".into(),
                percent_used: event::number(42.0).unwrap(),
                resets_at: Some("2026-11-15T10:00:00Z".into()),
            }],
            requests: 1,
            cost_usd: event::number(0.37),
        };
        WireUsage::new(reading, "dev@example.com", account, "device")
    }

    fn usage(at: Timestamp) -> WireUsage {
        usage_of(InstanceId::generate(), at)
    }

    fn event(at: Timestamp) -> WireEvent {
        event_of(InstanceId::generate(), at)
    }

    fn event_of(account: InstanceId, at: Timestamp) -> WireEvent {
        WireEvent::new(
            Report::new(EventType::SessionIdle).at(at),
            "dev@example.com",
            account,
            "device",
        )
    }

    fn sent_times(saved: &Saved) -> Vec<String> {
        saved
            .outbox
            .iter()
            .map(|event| {
                serde_json::to_value(event).unwrap()["occurredAt"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn the_outbox_keeps_the_newest_events_up_to_its_cap() {
        let mut saved = Saved::default();
        let now = Timestamp::now();
        let first = event(now);
        saved.push(first.clone());
        for _ in 0..MAX_OUTBOX {
            saved.push(event(now));
        }
        assert_eq!(saved.outbox.len(), MAX_OUTBOX);
        assert!(!saved.outbox.contains(&first), "the oldest went first");
    }

    #[test]
    fn the_outbox_drops_what_the_server_would_refuse_and_what_was_sent() {
        let mut saved = Saved::default();
        let now = Timestamp::now();
        let old = event(now - MAX_AGE - SignedDuration::from_secs(1));
        let recent = event(now - SignedDuration::from_hours(1));
        let sent = event(now);
        saved.push(old);
        saved.push(recent.clone());
        saved.push(sent.clone());
        saved.prune(now);
        saved.remove_sent(&[sent.id], &[]);
        let left: Vec<Uuid> = saved.outbox.iter().map(|event| event.id).collect();
        assert_eq!(left, [recent.id]);
    }

    #[test]
    fn an_accounts_events_get_strictly_later_times_in_the_order_queued() {
        let mut saved = Saved::default();
        let (account, other) = (InstanceId::generate(), InstanceId::generate());
        let ms = 1_800_000_000_123;
        let same = Timestamp::from_millisecond(ms).unwrap();
        let burst = [
            same,
            same + SignedDuration::from_micros(700),
            same + SignedDuration::from_micros(300),
            same - SignedDuration::from_secs(2),
        ];
        for at in burst {
            saved.push(event_of(account, at));
        }
        saved.push(event_of(other, same));
        saved.push(event_of(account, same + SignedDuration::from_secs(1)));
        assert_eq!(
            sent_times(&saved),
            [
                "2027-01-15T08:00:00.123Z",
                "2027-01-15T08:00:00.124Z",
                "2027-01-15T08:00:00.125Z",
                "2027-01-15T08:00:00.126Z",
                "2027-01-15T08:00:00.123Z",
                "2027-01-15T08:00:01.123Z",
            ],
            "a burst within one millisecond steps by 1 ms; a later time is kept; accounts apart"
        );
        assert_eq!(saved.latest[&account], ms + 1_000);
        assert_eq!(saved.latest[&other], ms);
    }

    #[test]
    fn event_times_keep_rising_after_a_restart_even_once_all_was_sent() {
        let mut saved = Saved::default();
        let account = InstanceId::generate();
        let at = Timestamp::from_millisecond(1_800_000_000_123).unwrap();
        saved.push(event_of(account, at));
        let ids: Vec<Uuid> = saved.outbox.iter().map(|event| event.id).collect();
        saved.remove_sent(&ids, &[]);
        assert!(saved.outbox.is_empty());

        let text = serde_json::to_vec(&saved).unwrap();
        let mut restarted: Saved = serde_json::from_slice(&text).unwrap();
        restarted.push(event_of(account, at - SignedDuration::from_millis(5)));
        assert_eq!(
            restarted.outbox[0].occurred_at,
            at + SignedDuration::from_millis(1),
            "never before the last one"
        );

        let older: Saved = serde_json::from_str(r#"{"accounts":{},"outbox":[]}"#).unwrap();
        assert!(older.latest.is_empty(), "a state saved before this reads");
    }

    #[test]
    fn lists_each_tracked_address_once() {
        let mut saved = Saved::default();
        for email in ["b@example.com", "a@example.com", "b@example.com"] {
            saved.accounts.insert(
                InstanceId::generate(),
                Seat {
                    email: email.into(),
                    linux: Linux::Down,
                    has_hook: false,
                    installed: None,
                },
            );
        }
        assert_eq!(saved.present(), ["a@example.com", "b@example.com"]);
    }

    #[test]
    fn the_state_round_trips_through_json() {
        let mut saved = Saved::default();
        saved.accounts.insert(
            InstanceId::generate(),
            Seat {
                email: "dev@example.com".into(),
                linux: Linux::Failed {
                    since: Timestamp::from_second(1_800_000_000).unwrap(),
                },
                has_hook: true,
                installed: Some(MonitorHooksVersion::current()),
            },
        );
        saved.push(event(
            Timestamp::from_millisecond(1_800_000_000_123).unwrap(),
        ));
        let text = serde_json::to_vec(&saved).unwrap();
        assert_eq!(serde_json::from_slice::<Saved>(&text).unwrap(), saved);
    }

    #[test]
    fn too_many_readings_cost_the_oldest_readings_never_an_event() {
        let mut saved = Saved::default();
        let now = Timestamp::now();
        let first = usage(now);
        saved.push(event(now));
        saved.push_usage(first.clone());
        for _ in 0..MAX_READINGS {
            saved.push_usage(usage(now));
        }
        assert_eq!(saved.usage.len(), MAX_READINGS);
        assert!(!saved.usage.contains(&first), "the oldest went first");
        assert_eq!(saved.outbox.len(), 1, "the events stay");

        for _ in 0..MAX_OUTBOX {
            saved.push(event(now));
        }
        assert_eq!(saved.outbox.len(), MAX_OUTBOX);
        assert_eq!(
            saved.usage.len(),
            MAX_READINGS,
            "events never cost readings"
        );
    }

    #[test]
    fn readings_go_when_too_old_sent_or_their_seat_is_no_longer_listed() {
        let mut saved = Saved::default();
        let now = Timestamp::now();
        let old = usage(now - MAX_AGE - SignedDuration::from_secs(1));
        let recent = usage(now - SignedDuration::from_hours(1));
        let sent = usage(now);
        let mut elsewhere = usage(now);
        elsewhere.email = "gone@example.com".into();
        for reading in [&old, &recent, &sent, &elsewhere] {
            saved.push_usage(reading.clone());
        }
        let kept_event = event(now);
        saved.push(kept_event.clone());
        assert!(saved.prune(now));
        assert!(!saved.prune(now), "nothing more is too old");
        saved.remove_sent(&[], &[sent.id]);
        assert!(saved.keep_listed(|email| email == "dev@example.com"));
        assert!(!saved.keep_listed(|email| email == "dev@example.com"));
        let left: Vec<Uuid> = saved.usage.iter().map(|usage| usage.id).collect();
        assert_eq!(left, [recent.id]);
        assert_eq!(saved.outbox.len(), 1);
        saved.remove_sent(&[kept_event.id], &[]);
        assert!(saved.outbox.is_empty());
        assert_eq!(saved.usage.len(), 1, "an event's id doesn't take a reading");
    }

    #[test]
    fn waiting_readings_count_only_while_they_are_sent() {
        let mut saved = Saved::default();
        assert!(!saved.is_waiting(true));
        saved.push_usage(usage(Timestamp::now()));
        assert!(saved.is_waiting(true));
        assert!(!saved.is_waiting(false), "the server doesn't take them");
        saved.push(event(Timestamp::now()));
        assert!(saved.is_waiting(false));
    }

    #[test]
    fn readings_and_their_ids_survive_a_restart() {
        let mut saved = Saved::default();
        let reading = usage(Timestamp::from_millisecond(1_800_000_000_123).unwrap());
        saved.push_usage(reading.clone());
        saved.push(event(Timestamp::now()));
        let text = serde_json::to_vec(&saved).unwrap();
        let restarted: Saved = serde_json::from_slice(&text).unwrap();
        assert_eq!(restarted, saved);
        assert_eq!(
            restarted.usage[0].id, reading.id,
            "sent again under the same id"
        );

        let older: Saved = serde_json::from_str(r#"{"accounts":{},"outbox":[]}"#).unwrap();
        assert!(
            older.usage.is_empty(),
            "a state saved before readings reads"
        );
    }

    #[test]
    fn full_queues_of_the_largest_events_and_readings_can_be_read_back() {
        let account = InstanceId::generate();
        let now = Timestamp::now();
        let email = format!("{}@example.com", "e".repeat(300));
        let mut saved = Saved::default();
        let mut large = event_of(account, now);
        large.email.clone_from(&email);
        large.session = Some("s".repeat(64));
        large.project = Some("\u{5c08}".repeat(128));
        for _ in 0..MAX_OUTBOX {
            saved.outbox.push_back(large.clone());
        }
        let mut reading = usage_of(account, now);
        reading.email = email;
        reading.session = "s".repeat(64);
        reading.limits = (0..8)
            .map(|_| Limit {
                kind: "k".repeat(64),
                percent_used: event::number(99.123_456_789).unwrap(),
                resets_at: Some("2026-11-15T10:00:00.123456789+08:00".into()),
            })
            .collect();
        reading.cost_usd = event::number(12_345.678_901_234);
        for _ in 0..MAX_READINGS {
            saved.usage.push_back(reading.clone());
        }
        let body = serde_json::to_vec(&saved).unwrap().len();
        // Sealing writes the body in base64 beside a MAC.
        let sealed = body.div_ceil(3) * 4 + 1024;
        assert!(
            (sealed as u64) < LIMIT,
            "{sealed} bytes sealed, {LIMIT} readable"
        );
    }

    fn due(days_left: i32) -> Due {
        Due {
            expires_at: Timestamp::from_second(1_800_000_000).unwrap(),
            expired: days_left < 0,
            days_left,
        }
    }

    fn tracking(emails: &[&str]) -> Saved {
        let mut saved = Saved::default();
        for email in emails {
            saved.accounts.insert(
                InstanceId::generate(),
                Seat {
                    email: (*email).to_owned(),
                    linux: Linux::Down,
                    has_hook: false,
                    installed: None,
                },
            );
        }
        saved
    }

    fn answer(seats: &[(&str, i32)], interval_minutes: u32) -> Renewals {
        Renewals {
            seats: seats
                .iter()
                .map(|(email, days)| ((*email).to_owned(), due(*days)))
                .collect(),
            reminder: Some(Reminder {
                interval_minutes,
                ..Reminder::default()
            }),
        }
    }

    #[test]
    fn a_seat_the_answer_leaves_out_is_no_longer_due() {
        let mut saved = tracking(&["a@example.com", "b@example.com"]);
        let present = ["a@example.com".to_owned(), "b@example.com".to_owned()];
        assert!(saved.renewed(
            &present,
            answer(&[("a@example.com", 2), ("b@example.com", -1)], 45)
        ));
        assert_eq!(saved.renewals.len(), 2);
        assert_eq!(saved.reminder.as_ref().unwrap().interval_minutes, 45);
        assert!(!saved.renewed(
            &present,
            answer(&[("a@example.com", 2), ("b@example.com", -1)], 45)
        ));

        // `a` was renewed; `b`'s days moved on.
        assert!(saved.renewed(&present, answer(&[("b@example.com", -2)], 45)));
        assert_eq!(saved.renewals.keys().collect::<Vec<_>>(), ["b@example.com"]);
        assert_eq!(saved.renewals["b@example.com"].days_left, -2);

        // An answer from a server without renewals: nothing is due.
        assert!(saved.renewed(&present, Renewals::default()));
        assert!(saved.renewals.is_empty());
        assert_eq!(saved.reminder, None);
    }

    #[test]
    fn an_answer_speaks_only_for_the_seats_its_request_listed() {
        let mut saved = tracking(&["a@example.com", "b@example.com"]);
        let both = ["a@example.com".to_owned(), "b@example.com".to_owned()];
        saved.renewed(
            &both,
            answer(&[("a@example.com", 2), ("b@example.com", 1)], 30),
        );
        let only_a = ["a@example.com".to_owned()];
        saved.renewed(&only_a, answer(&[("b@example.com", 9)], 60));
        assert_eq!(saved.renewals.keys().collect::<Vec<_>>(), ["b@example.com"]);
        assert_eq!(
            saved.renewals["b@example.com"].days_left, 1,
            "not listed, not changed"
        );
        assert_eq!(
            saved.reminder.as_ref().unwrap().interval_minutes,
            30,
            "an answer with nothing due for its seats keeps the reminder of those still due"
        );
        assert!(saved.forget_renewal("b@example.com"));
        assert!(!saved.forget_renewal("b@example.com"));
        assert_eq!(saved.reminder, None);
    }

    #[test]
    fn seats_no_longer_tracked_are_not_kept_due() {
        let mut saved = tracking(&["a@example.com"]);
        let listed = ["a@example.com".to_owned(), "gone@example.com".to_owned()];
        saved.renewed(
            &listed,
            answer(&[("a@example.com", 2), ("gone@example.com", 2)], 30),
        );
        assert_eq!(saved.renewals.keys().collect::<Vec<_>>(), ["a@example.com"]);
    }

    #[test]
    fn renewals_survive_a_restart_and_older_states_read() {
        let mut saved = tracking(&["seat@example.com"]);
        saved.renewed(
            &["seat@example.com".to_owned()],
            Renewals {
                seats: [("seat@example.com".to_owned(), due(2))].into(),
                reminder: Some(Reminder {
                    interval_minutes: 30,
                    title: Some("Expiring".into()),
                    body: Some("{email} expires on {date}".into()),
                    expired_title: None,
                    expired_body: None,
                }),
            },
        );
        let text = serde_json::to_vec(&saved).unwrap();
        let restarted: Saved = serde_json::from_slice(&text).unwrap();
        assert_eq!(restarted, saved);

        let quiet = serde_json::to_value(Saved::default()).unwrap();
        assert!(quiet.get("renewals").is_none() && quiet.get("reminder").is_none());
        let older: Saved = serde_json::from_str(r#"{"accounts":{},"outbox":[]}"#).unwrap();
        assert!(older.renewals.is_empty() && older.reminder.is_none());
    }

    #[test]
    fn the_sign_ins_survive_a_restart_and_older_states_read() {
        let saved = Saved {
            signed_in: [(InstanceId::generate(), "seat@example.com".to_owned())].into(),
            ..Saved::default()
        };
        let text = serde_json::to_vec(&saved).unwrap();
        let restarted: Saved = serde_json::from_slice(&text).unwrap();
        assert_eq!(restarted, saved);

        let quiet = serde_json::to_value(Saved::default()).unwrap();
        assert!(quiet.get("signedIn").is_none());
        let older: Saved = serde_json::from_str(r#"{"accounts":{},"outbox":[]}"#).unwrap();
        assert!(older.signed_in.is_empty());
        let test_build: Saved = serde_json::from_str(
            r#"{"accounts":{},"restricted":{"salt":"00","hashes":[]},"signedIn":{}}"#,
        )
        .unwrap();
        assert_eq!(
            test_build,
            Saved::default(),
            "the list it kept is left for the database"
        );
    }

    #[test]
    fn claude_desktops_seats_are_kept_apart_from_the_accounts_own() {
        let (seat, desktop) = (InstanceId::generate(), InstanceId::generate());
        let mut saved = tracking(&[]);
        saved.desktops.insert(
            desktop,
            DesktopSeat {
                email: "seat@example.com".into(),
                has_hook: false,
                installed: None,
            },
        );
        assert!(
            saved.present().is_empty(),
            "present only with a session open"
        );
        assert!(saved.is_reported(desktop) && !saved.is_reported(seat));
        assert!(saved.hook(seat).is_none());
        let (has_hook, installed) = saved.hook(desktop).unwrap();
        *has_hook = true;
        *installed = Some(MonitorHooksVersion::current());

        let value = serde_json::to_value(&saved).unwrap();
        assert_eq!(
            value["accounts"],
            serde_json::json!({}),
            "an earlier version takes none of them for a seat"
        );
        let restarted: Saved = serde_json::from_value(value).unwrap();
        assert_eq!(restarted, saved);
        assert!(restarted.desktops[&desktop].has_hook);
        let quiet = serde_json::to_value(Saved::default()).unwrap();
        assert!(quiet.get("desktops").is_none());
        let older: Saved = serde_json::from_str(r#"{"accounts":{},"outbox":[]}"#).unwrap();
        assert!(older.desktops.is_empty());
    }

    #[test]
    fn the_cleanup_list_survives_and_goes_when_empty() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files::new(dir.path());
        assert!(files.load_cleanup().is_empty());
        let accounts: BTreeSet<InstanceId> = [InstanceId::generate()].into();
        files.save_cleanup(&accounts).unwrap();
        assert_eq!(files.load_cleanup(), accounts);
        files.save_cleanup(&BTreeSet::new()).unwrap();
        assert!(!dir.path().join("monitoring/cleanup.json").exists());
    }
}
