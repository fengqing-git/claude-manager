//! Every account's usage, not only the ones that take tasks: what an account's Claude Code
//! reports through the plugin interface the chat tabs and monitored seats already use
//! (`$.session.usage().rateLimits`, as the bridge's `usage` event and `cm`'s `Usage` line carry
//! it) goes into the same book as the delegated runs' readings, and the phones' overview reads
//! each account's windows back from it. Nothing here starts `claude` or reads its files.

use std::sync::PoisonError;

use cm_model::InstanceId;
use jiff::Timestamp;

use super::super::Team;
use super::book::Reading;

/// Longest window kind taken from a session's report; the book keeps up to 64 bytes.
const MAX_KIND_LEN: usize = 48;

/// One rate limit as a session reports it: Claude Code's window name, the share used (0–100)
/// and when the window resets, as the plugin hands them on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SessionLimit<'a> {
    pub(crate) kind: &'a str,
    pub(crate) percent_used: f64,
    pub(crate) resets_at: Option<&'a str>,
}

/// One window of an account's usage that still says something now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UsageWindow {
    pub(crate) kind: String,
    pub(crate) used_percent: Option<u8>,
    pub(crate) resets_at: Option<Timestamp>,
    pub(crate) is_limited: bool,
    pub(crate) observed_at: Timestamp,
    /// With `is_limited`, when the account may work again.
    pub(crate) limited_until: Timestamp,
}

impl Team {
    /// Takes the limits one of `account`'s sessions reported: kept and told as any other
    /// reading. A kind that is not Claude Code's plain `[a-z0-9_]` name, or a share that is not a
    /// number from 0 to 100, is left out.
    pub(crate) async fn observe_session_usage(
        &self,
        account: InstanceId,
        limits: &[SessionLimit<'_>],
    ) {
        let now = Timestamp::now();
        let readings: Vec<(String, Reading)> = limits
            .iter()
            .filter_map(|limit| reading_of(limit, now))
            .collect();
        self.observe_quota(account, readings).await;
    }

    /// `account`'s windows that have not reset since they were read; none while it is paid for
    /// by use.
    pub(crate) fn usage_of(&self, account: InstanceId, now: Timestamp) -> Vec<UsageWindow> {
        if self.linux.is_paid_by_use(account) {
            return Vec::new();
        }
        self.quota
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .readings(account)
            .into_iter()
            .filter(|(_, reading)| reading.is_current(now))
            .map(|(kind, reading)| UsageWindow {
                kind,
                used_percent: reading.used_percent,
                resets_at: reading.resets_at,
                is_limited: reading.is_limited,
                observed_at: reading.observed_at,
                limited_until: reading.limited_until(),
            })
            .collect()
    }

    /// The next moment a window read so far resets or stops counting, after `now`.
    pub(crate) fn usage_next_change(&self, now: Timestamp) -> Option<Timestamp> {
        let book = self.quota.lock().unwrap_or_else(PoisonError::into_inner);
        let accounts: Vec<InstanceId> = book.accounts().collect();
        accounts
            .into_iter()
            .flat_map(|account| book.readings(account))
            .map(|(_, reading)| reading)
            .filter(|reading| reading.is_current(now))
            .map(|reading| reading.limited_until())
            .min()
    }
}

fn reading_of(limit: &SessionLimit<'_>, now: Timestamp) -> Option<(String, Reading)> {
    let is_plain = (1..=MAX_KIND_LEN).contains(&limit.kind.len())
        && limit
            .kind
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_');
    if !is_plain || !(0.0..=100.0).contains(&limit.percent_used) {
        return None;
    }
    // Within 0–100 just above, so the cast cannot truncate.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let used = limit.percent_used.round() as u8;
    let resets_at = limit
        .resets_at
        .and_then(|text| text.parse::<Timestamp>().ok());
    Some((
        limit.kind.to_owned(),
        Reading {
            used_percent: Some(used),
            resets_at,
            is_limited: used >= 100,
            observed_at: now,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> Timestamp {
        Timestamp::from_second(1_800_000_000).unwrap()
    }

    #[test]
    fn a_sessions_report_reads_as_a_reading_of_its_window() {
        let limit = SessionLimit {
            kind: "five_hour",
            percent_used: 42.4,
            resets_at: Some("2027-01-15T10:00:00Z"),
        };
        let (kind, reading) = reading_of(&limit, now()).unwrap();
        assert_eq!(kind, "five_hour");
        assert_eq!(reading.used_percent, Some(42));
        assert!(!reading.is_limited);
        assert_eq!(reading.resets_at, "2027-01-15T10:00:00Z".parse().ok());
        let full = SessionLimit {
            kind: "seven_day_opus",
            percent_used: 100.0,
            resets_at: None,
        };
        let (_, reading) = reading_of(&full, now()).unwrap();
        assert!(reading.is_limited);
    }

    #[test]
    fn odd_reports_are_left_out() {
        for (kind, percent) in [
            ("Five Hour", 10.0),
            ("", 10.0),
            ("five_hour", -1.0),
            ("five_hour", 100.5),
            ("five_hour", f64::NAN),
        ] {
            let limit = SessionLimit {
                kind,
                percent_used: percent,
                resets_at: None,
            };
            assert!(reading_of(&limit, now()).is_none(), "{kind:?} {percent}");
        }
        let long = "k".repeat(MAX_KIND_LEN + 1);
        let limit = SessionLimit {
            kind: &long,
            percent_used: 1.0,
            resets_at: None,
        };
        assert!(reading_of(&limit, now()).is_none());
        let unreadable_reset = SessionLimit {
            kind: "seven_day",
            percent_used: 3.0,
            resets_at: Some("next tuesday"),
        };
        assert_eq!(
            reading_of(&unreadable_reset, now()).unwrap().1.resets_at,
            None
        );
    }
}
