//! Why a 駕駛員 cannot go on: a turn that ended on a usage limit or a sign-in, as Claude Code
//! worded it (with the tasks' reading of its reset time, `team/cause.rs`), and the accounts
//! passed over for a while because of it. 駕駛員 changes hands on any limit at once.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use cm_model::InstanceId;
use cm_proto::{TeamHandoverCause, TeamQuotaWindow};
use jiff::{SignedDuration, Timestamp};

use super::lock;

/// How long an account that reached a 5-hour limit is passed over when nothing says when it
/// resets; it is tried again then, and passed over again if it is still limited.
const FIVE_HOUR_AWAY: SignedDuration = SignedDuration::from_hours(1);
const WEEKLY_AWAY: SignedDuration = SignedDuration::from_hours(6);
/// An account whose sign-in ended, or whose conversation could not start.
const SIGNED_OUT_AWAY: SignedDuration = SignedDuration::from_mins(10);
const UNAVAILABLE_AWAY: SignedDuration = SignedDuration::from_mins(2);
/// One whose Claude Code refuses the conversation until the person changes something.
const REFUSED_AWAY: SignedDuration = SignedDuration::from_mins(15);

/// What ended a turn, as far as a change of leads goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Trouble {
    Limit(TeamHandoverCause),
    SignedOut,
}

impl Trouble {
    pub(super) fn cause(self) -> TeamHandoverCause {
        match self {
            Self::Limit(cause) => cause,
            Self::SignedOut => TeamHandoverCause::SignInEnded,
        }
    }

    /// How long its account is passed over when nothing says better.
    fn away(self) -> SignedDuration {
        match self {
            Self::Limit(TeamHandoverCause::WeeklyLimit) => WEEKLY_AWAY,
            Self::Limit(_) => FIVE_HOUR_AWAY,
            Self::SignedOut => SIGNED_OUT_AWAY,
        }
    }
}

/// What Claude Code's words for a failed turn (`turn_error`'s detail) say, if anything a change
/// of leads cares about. A rate limit of the API itself (429) passes within minutes and is not
/// one: only the subscription's limits are.
pub(super) fn trouble(detail: &str) -> Option<Trouble> {
    let lowered = detail.to_lowercase();
    if crate::team::says_signed_out(&lowered) {
        return Some(Trouble::SignedOut);
    }
    let is_limited = [
        "usage limit",
        "limit reached",
        "hit your limit",
        "you've hit your",
        "you\u{2019}ve hit your",
        "out of extra usage",
    ]
    .iter()
    .any(|phrase| lowered.contains(phrase));
    if !is_limited {
        return None;
    }
    let is_weekly = match crate::team::limit_window(&lowered) {
        Some(TeamQuotaWindow::Weekly) => true,
        Some(TeamQuotaWindow::FiveHour) => false,
        None => ["weekly", "7-day", "7 day", "seven-day"]
            .iter()
            .any(|word| lowered.contains(word)),
    };
    Some(Trouble::Limit(if is_weekly {
        TeamHandoverCause::WeeklyLimit
    } else {
        TeamHandoverCause::FiveHourLimit
    }))
}

/// When a limit Claude Code's words name resets, read as the tasks' limits are
/// (`team/cause.rs`): only when the words say; this computer's time zone unless they name one.
pub(super) fn reset_of(detail: &str, now: Timestamp) -> Option<Timestamp> {
    let reset = crate::team::limit_reset(detail)?;
    let until = crate::team::limit_until(Some(&reset), now, &jiff::tz::TimeZone::system());
    (until > now).then_some(until)
}

/// An account passed over until `until`, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Away {
    pub(super) until: Timestamp,
    pub(super) cause: TeamHandoverCause,
    /// In plain words, when the cause alone does not say.
    pub(super) detail: Option<String>,
}

/// A lead's sign-in: an account, and whether it is its second one.
pub(super) type Key = (InstanceId, bool);

#[derive(Default)]
pub(super) struct Book(Mutex<HashMap<Key, Away>>);

impl Book {
    fn lock(&self) -> MutexGuard<'_, HashMap<Key, Away>> {
        lock(&self.0)
    }

    /// `account` ran into `trouble` at `now`; `until` is when it is known to be over.
    pub(super) fn ran_into(
        &self,
        key: Key,
        trouble: Trouble,
        until: Option<Timestamp>,
        now: Timestamp,
    ) {
        let until = until
            .filter(|until| *until > now)
            .unwrap_or_else(|| now.saturating_add(trouble.away()).unwrap_or(now));
        self.keep_away(key, until, trouble.cause(), None);
    }

    /// `account` could not take a goal at `now`, as `detail` says.
    pub(super) fn unavailable(&self, key: Key, detail: Option<String>, now: Timestamp) {
        let until = now.saturating_add(UNAVAILABLE_AWAY).unwrap_or(now);
        self.keep_away(key, until, TeamHandoverCause::Unavailable, detail);
    }

    /// `account`'s Claude Code refused a goal's conversation at `now`, in these words.
    pub(super) fn refused(&self, key: Key, words: String, now: Timestamp) {
        let until = now.saturating_add(REFUSED_AWAY).unwrap_or(now);
        self.keep_away(key, until, TeamHandoverCause::Unavailable, Some(words));
    }

    /// The person is there, and may have changed what kept it from taking a goal.
    pub(super) fn forget_unavailable(&self, key: Key) {
        let mut book = self.lock();
        if book
            .get(&key)
            .is_some_and(|away| away.cause == TeamHandoverCause::Unavailable)
        {
            book.remove(&key);
        }
    }

    fn keep_away(
        &self,
        key: Key,
        until: Timestamp,
        cause: TeamHandoverCause,
        detail: Option<String>,
    ) {
        let away = Away {
            until,
            cause,
            detail,
        };
        self.lock().insert(key, away);
    }

    /// Why `account` is passed over at `now`, if it is.
    pub(super) fn away(&self, key: Key, now: Timestamp) -> Option<Away> {
        let mut book = self.lock();
        book.retain(|_, away| away.until > now);
        book.get(&key).cloned()
    }

    /// Its limit is over: it is no longer passed over for that.
    pub(super) fn forget_limit(&self, key: Key) {
        let mut book = self.lock();
        let is_limit = book.get(&key).is_some_and(|away| {
            matches!(
                away.cause,
                TeamHandoverCause::FiveHourLimit | TeamHandoverCause::WeeklyLimit
            )
        });
        if is_limit {
            book.remove(&key);
        }
    }

    /// Its sign-in came back: it is no longer passed over for that.
    pub(super) fn forget_signed_out(&self, key: Key) {
        let mut book = self.lock();
        if book
            .get(&key)
            .is_some_and(|away| away.cause == TeamHandoverCause::SignInEnded)
        {
            book.remove(&key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_claude_codes_words_for_a_limit_or_a_sign_in() {
        assert_eq!(
            trouble("You've hit your limit · resets 3pm (Asia/Taipei)"),
            Some(Trouble::Limit(TeamHandoverCause::FiveHourLimit))
        );
        assert_eq!(
            trouble("You\u{2019}ve hit your weekly limit · resets Dec 1"),
            Some(Trouble::Limit(TeamHandoverCause::WeeklyLimit))
        );
        assert_eq!(
            trouble("Claude usage limit reached. Your limit will reset at 5pm"),
            Some(Trouble::Limit(TeamHandoverCause::FiveHourLimit))
        );
        assert_eq!(
            trouble("Invalid API key · Please run /login"),
            Some(Trouble::SignedOut)
        );
        assert_eq!(trouble("API Error: 429 Rate limit exceeded"), None);
        assert_eq!(trouble("API Error: 500 overloaded"), None);
    }

    #[test]
    fn reads_the_reset_time_when_the_words_give_one() {
        let now = Timestamp::from_second(1_764_000_000).unwrap();
        let until = reset_of("You've hit your limit · resets in 2 hours", now).unwrap();
        assert_eq!(until.duration_since(now).as_secs(), 2 * 60 * 60);
        assert_eq!(
            reset_of("You've hit your limit", now),
            None,
            "the fallback is the book's"
        );
    }

    #[test]
    fn passes_an_account_over_until_its_time() {
        let book = Book::default();
        let (member, now) = ((InstanceId::generate(), false), Timestamp::UNIX_EPOCH);
        book.ran_into(
            member,
            Trouble::Limit(TeamHandoverCause::FiveHourLimit),
            None,
            now,
        );
        let away = book.away(member, now).unwrap();
        assert_eq!(away.until, now.saturating_add(FIVE_HOUR_AWAY).unwrap());
        assert!(book.away(member, away.until).is_none(), "over by then");
        let later = now.saturating_add(SignedDuration::from_hours(3)).unwrap();
        book.ran_into(member, Trouble::SignedOut, Some(later), now);
        assert_eq!(
            book.away(member, now).unwrap().until,
            later,
            "a known time wins"
        );
        book.forget_signed_out(member);
        assert!(book.away(member, now).is_none());
        book.unavailable(member, Some("Linux did not start".into()), now);
        let away = book.away(member, now).unwrap();
        assert_eq!(away.cause, TeamHandoverCause::Unavailable);
        assert_eq!(away.detail.as_deref(), Some("Linux did not start"));
    }
}
