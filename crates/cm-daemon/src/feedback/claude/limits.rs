//! How often Claude may report: a few reports an hour and a day for each account, fewer than
//! the server's daily limit for all of them together (the person keeps room for their own),
//! and the same summary once a day. Sent reports come from the ledger, so the limits outlast a
//! restart; failed tries count against the account's hour only, so a loop of retries stops.

use cm_model::InstanceId;
use jiff::{SignedDuration, Timestamp};

pub(super) const ACCOUNT_PER_HOUR: usize = 3;
pub(super) const ACCOUNT_PER_DAY: usize = 6;
pub(super) const ALL_PER_HOUR: usize = 6;
pub(super) const ALL_PER_DAY: usize = 8;
const HOUR: SignedDuration = SignedDuration::from_hours(1);
const DAY: SignedDuration = SignedDuration::from_hours(24);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Pending,
    Sent,
    Failed,
}

#[derive(Debug, Clone)]
struct Entry {
    id: u64,
    instance: InstanceId,
    at: Timestamp,
    state: State,
    key: String,
    reference: Option<String>,
}

/// One report sent earlier, as the ledger remembers it.
#[derive(Debug, Clone)]
pub(super) struct Earlier {
    pub(super) instance: InstanceId,
    pub(super) at: Timestamp,
    pub(super) key: String,
    pub(super) reference: String,
}

#[derive(Debug, Default)]
pub(super) struct Limiter {
    is_loaded: bool,
    entries: Vec<Entry>,
    next: u64,
}

/// Why a report may not go now, and from when it may.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Refused {
    /// The same summary went out less than a day ago (or is going out now).
    Duplicate {
        reference: Option<String>,
        until: Timestamp,
    },
    Limit {
        is_account: bool,
        is_hour: bool,
        limit: usize,
        until: Timestamp,
    },
}

impl Limiter {
    pub(super) fn is_loaded(&self) -> bool {
        self.is_loaded
    }

    /// Takes in what the ledger remembers; called once, before the first reservation.
    pub(super) fn load(&mut self, earlier: Vec<Earlier>) {
        for sent in earlier {
            let id = self.next_id();
            self.entries.push(Entry {
                id,
                instance: sent.instance,
                at: sent.at,
                state: State::Sent,
                key: sent.key,
                reference: Some(sent.reference),
            });
        }
        self.is_loaded = true;
    }

    fn next_id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// Holds a place for a report of `instance` with the summary `key`, or says why not.
    pub(super) fn reserve(
        &mut self,
        instance: InstanceId,
        key: &str,
        now: Timestamp,
    ) -> Result<u64, Refused> {
        self.check(instance, key, now)?;
        let id = self.next_id();
        self.entries.push(Entry {
            id,
            instance,
            at: now,
            state: State::Pending,
            key: key.to_owned(),
            reference: None,
        });
        Ok(id)
    }

    /// Whether a report of `instance` with the summary `key` may go now.
    pub(super) fn check(
        &mut self,
        instance: InstanceId,
        key: &str,
        now: Timestamp,
    ) -> Result<(), Refused> {
        self.entries
            .retain(|entry| now.duration_since(entry.at) < DAY);
        if let Some(same) = self
            .entries
            .iter()
            .filter(|entry| entry.key == key && entry.state != State::Failed)
            .max_by_key(|entry| entry.at)
        {
            return Err(Refused::Duplicate {
                reference: same.reference.clone(),
                until: same.at + DAY,
            });
        }
        let checks = [
            (true, true, ACCOUNT_PER_HOUR),
            (true, false, ACCOUNT_PER_DAY),
            (false, true, ALL_PER_HOUR),
            (false, false, ALL_PER_DAY),
        ];
        for (is_account, is_hour, limit) in checks {
            let window = if is_hour { HOUR } else { DAY };
            let mut times: Vec<Timestamp> = self
                .entries
                .iter()
                .filter(|entry| !is_account || entry.instance == instance)
                // A failed try counts against the account's hour only.
                .filter(|entry| entry.state != State::Failed || (is_account && is_hour))
                .filter(|entry| now.duration_since(entry.at) < window)
                .map(|entry| entry.at)
                .collect();
            if times.len() >= limit {
                times.sort_unstable();
                let until = times[times.len() - limit] + window;
                return Err(Refused::Limit {
                    is_account,
                    is_hour,
                    limit,
                    until,
                });
            }
        }
        Ok(())
    }

    /// The reservation's report went out as `reference`, or (with `None`) did not.
    pub(super) fn finish(&mut self, id: u64, reference: Option<String>) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
            entry.state = if reference.is_some() {
                State::Sent
            } else {
                State::Failed
            };
            entry.reference = reference;
        }
    }
}

impl Refused {
    /// What Claude reads: why, and when it may send again.
    pub(super) fn message(&self, now: Timestamp) -> String {
        match self {
            Self::Duplicate {
                reference: Some(reference),
                until,
            } => format!(
                "a report with the same summary was already sent as {reference} in the last 24 hours, so it was not sent again. Tell the user it was already reported. If something new happened, describe what is different in a new summary; the same summary can be sent again after {}.",
                when(*until, now)
            ),
            Self::Duplicate {
                reference: None,
                until,
            } => format!(
                "a report with the same summary is being sent right now, so it was not sent twice; the same summary can be sent again after {}.",
                when(*until, now)
            ),
            Self::Limit {
                is_account,
                is_hour,
                limit,
                until,
            } => {
                let whose = if *is_account {
                    "this account's Claude"
                } else {
                    "the Claude of all accounts together"
                };
                let span = if *is_hour { "an hour" } else { "a day" };
                format!(
                    "Claude Manager takes at most {limit} reports {span} from {whose}, and that many were already sent or tried. The next can be sent after {}. Do not retry before then; tell the user what you wanted to report instead.",
                    when(*until, now)
                )
            }
        }
    }
}

/// `2026-11-17T15:04:00Z (in about 23 minutes)`.
pub(super) fn when(until: Timestamp, now: Timestamp) -> String {
    let seconds = until.duration_since(now).as_secs().max(0);
    let minutes = (seconds + 59) / 60;
    let at = Timestamp::from_second(until.as_second()).unwrap_or(until);
    match minutes {
        0 | 1 => format!("{at} (in about a minute)"),
        2..120 => format!("{at} (in about {minutes} minutes)"),
        _ => format!("{at} (in about {} hours)", (minutes + 59) / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(minutes: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000).unwrap() + SignedDuration::from_mins(minutes)
    }

    #[test]
    fn an_account_sends_three_an_hour_and_six_a_day() {
        let mut limiter = Limiter::default();
        let account = InstanceId::generate();
        for minute in 0..3 {
            let id = limiter
                .reserve(account, &format!("k{minute}"), at(minute))
                .unwrap();
            limiter.finish(id, Some(format!("R{minute}")));
        }
        let refused = limiter.reserve(account, "k3", at(10)).unwrap_err();
        assert_eq!(
            refused,
            Refused::Limit {
                is_account: true,
                is_hour: true,
                limit: 3,
                until: at(60),
            }
        );
        let message = refused.message(at(10));
        assert!(
            message.contains("at most 3 reports an hour from this account's Claude"),
            "{message}"
        );
        assert!(message.contains("in about 50 minutes"), "{message}");
        // Another account is not held back by this one.
        assert!(
            limiter
                .reserve(InstanceId::generate(), "other", at(10))
                .is_ok()
        );
        for (index, minute) in [61, 62, 63].into_iter().enumerate() {
            let id = limiter
                .reserve(account, &format!("d{index}"), at(minute))
                .unwrap();
            limiter.finish(id, Some(format!("D{index}")));
        }
        let refused = limiter.reserve(account, "d9", at(130)).unwrap_err();
        assert!(matches!(
            refused,
            Refused::Limit { is_account: true, is_hour: false, limit: 6, until } if until == at(24 * 60)
        ));
    }

    #[test]
    fn all_accounts_together_stay_under_the_server_limit() {
        let mut limiter = Limiter::default();
        let mut minute = 0;
        for round in 0..8 {
            let id = limiter
                .reserve(InstanceId::generate(), &format!("k{round}"), at(minute))
                .unwrap();
            limiter.finish(id, Some(format!("R{round}")));
            minute += 11;
        }
        let refused = limiter
            .reserve(InstanceId::generate(), "k9", at(minute))
            .unwrap_err();
        assert!(matches!(
            refused,
            Refused::Limit {
                is_account: false,
                is_hour: false,
                limit: 8,
                ..
            }
        ));
        assert!(
            refused
                .message(at(minute))
                .contains("all accounts together")
        );
    }

    #[test]
    fn six_in_an_hour_across_accounts_pause_everyone() {
        let mut limiter = Limiter::default();
        for round in 0..6 {
            limiter
                .reserve(InstanceId::generate(), &format!("k{round}"), at(round))
                .unwrap();
        }
        assert!(matches!(
            limiter.reserve(InstanceId::generate(), "k7", at(7)),
            Err(Refused::Limit {
                is_account: false,
                is_hour: true,
                limit: 6,
                ..
            })
        ));
    }

    #[test]
    fn the_same_summary_goes_once_a_day_but_a_failure_may_be_retried() {
        let mut limiter = Limiter::default();
        let account = InstanceId::generate();
        let id = limiter.reserve(account, "same", at(0)).unwrap();
        assert!(matches!(
            limiter.reserve(InstanceId::generate(), "same", at(1)),
            Err(Refused::Duplicate {
                reference: None,
                ..
            })
        ));
        limiter.finish(id, None);
        let id = limiter.reserve(account, "same", at(2)).unwrap();
        limiter.finish(id, Some("K7M2Q9XD".into()));
        let refused = limiter.reserve(account, "same", at(3)).unwrap_err();
        assert_eq!(
            refused,
            Refused::Duplicate {
                reference: Some("K7M2Q9XD".into()),
                until: at(2 + 24 * 60),
            }
        );
        assert!(refused.message(at(3)).contains("already sent as K7M2Q9XD"));
        assert!(limiter.reserve(account, "same", at(2 + 24 * 60)).is_ok());
    }

    #[test]
    fn failed_tries_hold_back_only_the_accounts_hour() {
        let mut limiter = Limiter::default();
        let account = InstanceId::generate();
        for minute in 0..3 {
            let id = limiter
                .reserve(account, &format!("k{minute}"), at(minute))
                .unwrap();
            limiter.finish(id, None);
        }
        assert!(limiter.reserve(account, "k3", at(5)).is_err());
        assert!(limiter.reserve(account, "k3", at(61)).is_ok());
    }

    #[test]
    fn remembers_what_the_ledger_holds() {
        let mut limiter = Limiter::default();
        assert!(!limiter.is_loaded());
        let account = InstanceId::generate();
        limiter.load(vec![Earlier {
            instance: account,
            at: at(0),
            key: "same".into(),
            reference: "OLD12345".into(),
        }]);
        assert!(limiter.is_loaded());
        assert!(matches!(
            limiter.reserve(account, "same", at(30)),
            Err(Refused::Duplicate { reference: Some(reference), .. }) if reference == "OLD12345"
        ));
    }

    #[test]
    fn retry_times_read_in_minutes_or_hours() {
        assert_eq!(
            when(at(23), at(0)),
            format!("{} (in about 23 minutes)", at(23))
        );
        assert!(when(at(600), at(0)).ends_with("(in about 10 hours)"));
        assert!(when(at(0), at(1)).ends_with("(in about a minute)"));
    }
}
