//! When each source of agents' usage is read (`docs/delegation.md`〈本機 agent 的額度〉):
//! Codex's records every minute (local files, nothing leaves the computer); Codex's
//! `app-server`, `agy` and vendors at most every 5 minutes, a host Claude Code's `/usage`
//! every 10 minutes; 15 minutes after a failure; a vendor that refused
//! the credential (401, 403) not again until the credential changes. A new credential lifts
//! the refusal and the failure's wait, never the 5 minutes, and a vendor's credential is itself
//! looked at no more often than its reads may run (Qoder's means reading cookie stores).

use std::collections::HashMap;
use std::path::PathBuf;

use jiff::{SignedDuration, Timestamp};

use super::vendor::Vendor;
use super::window::{Failure, Fingerprint};

const FAILURE_WAIT: SignedDuration = SignedDuration::from_mins(15);
/// A read that never ended (the daemon lost it) stops counting as under way after this.
const LOST_AFTER: SignedDuration = SignedDuration::from_mins(5);

/// One thing read, for every agent it serves: agents sharing a program or a sign-in share it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(in crate::team) enum Route {
    /// Codex's session records under this Codex home.
    CodexRecords(PathBuf),
    /// `codex app-server`'s `account/rateLimits/read`, of this program, with this Codex
    /// home when it has one of its own.
    CodexServer(PathBuf, Option<PathBuf>),
    /// `claude -p /usage` of this program, on this computer.
    ClaudeUsage(PathBuf),
    /// `agy -p /usage` of this program.
    Agy(PathBuf),
    Vendor(Vendor),
}

impl Route {
    /// How often it is read.
    fn every(&self) -> SignedDuration {
        match self {
            Self::CodexRecords(_) => SignedDuration::from_mins(1),
            Self::CodexServer(..) | Self::Agy(_) | Self::Vendor(_) => SignedDuration::from_mins(5),
            Self::ClaudeUsage(_) => SignedDuration::from_mins(10),
        }
    }

    /// Whether it asks a vendor (so a refusal stops it until the credential changes).
    fn is_vendor(&self) -> bool {
        matches!(self, Self::Vendor(_))
    }
}

/// How the last read of a route went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::team) enum Outcome {
    Read,
    Failed(Failure),
}

#[derive(Debug, Default)]
struct State {
    /// When the last read started.
    last: Option<Timestamp>,
    outcome: Option<Outcome>,
    /// The credential the last read went with (vendors).
    credential: Option<Fingerprint>,
    /// A read under way, since then.
    since: Option<Timestamp>,
    /// When a vendor's credential was last looked at.
    checked: Option<Timestamp>,
}

#[derive(Debug, Default)]
pub(in crate::team) struct Cadence {
    routes: HashMap<Route, State>,
}

impl Cadence {
    /// Whether a vendor's credential is worth looking at now: its reads may run again (a new
    /// credential never shortens their interval) and it was not looked at within that interval.
    /// Each look is recorded.
    pub(in crate::team) fn looks_at_credential(&mut self, route: &Route, now: Timestamp) -> bool {
        let every = route.every();
        let state = self.routes.entry(route.clone()).or_default();
        let is_idle = state.since.is_none_or(|since| since + LOST_AFTER <= now);
        let may_read = state.last.is_none_or(|last| last + every <= now);
        let is_due = state.checked.is_none_or(|checked| checked + every <= now);
        if !(is_idle && may_read && is_due) {
            return false;
        }
        state.checked = Some(now);
        true
    }

    /// Whether `route` is read now; `credential` is what tells a vendor's credential apart now
    /// (none: nothing to ask with).
    pub(in crate::team) fn is_due(
        &self,
        route: &Route,
        credential: Option<Fingerprint>,
        now: Timestamp,
    ) -> bool {
        if route.is_vendor() && credential.is_none() {
            return false;
        }
        self.may_start(route, credential, route.every(), now)
    }

    fn may_start(
        &self,
        route: &Route,
        credential: Option<Fingerprint>,
        every: SignedDuration,
        now: Timestamp,
    ) -> bool {
        let Some(state) = self.routes.get(route) else {
            return true;
        };
        if state.since.is_some_and(|since| since + LOST_AFTER > now) {
            return false;
        }
        let Some(last) = state.last else {
            return true;
        };
        // Signed in again: the refusal and the failure's wait are over, the interval is not.
        let is_new_credential = route.is_vendor() && state.credential != credential;
        let wait = match state.outcome {
            Some(Outcome::Failed(Failure::Denied)) if route.is_vendor() && !is_new_credential => {
                return false;
            }
            Some(Outcome::Failed(Failure::Failed | Failure::Denied)) if !is_new_credential => {
                FAILURE_WAIT.max(every)
            }
            _ => every,
        };
        last + wait <= now
    }

    /// A read of `route` starts; `false` when one is under way already.
    pub(in crate::team) fn begin(
        &mut self,
        route: &Route,
        credential: Option<Fingerprint>,
        now: Timestamp,
    ) -> bool {
        let state = self.routes.entry(route.clone()).or_default();
        if state.since.is_some_and(|since| since + LOST_AFTER > now) {
            return false;
        }
        state.since = Some(now);
        state.last = Some(now);
        state.credential = credential;
        true
    }

    pub(in crate::team) fn end(&mut self, route: &Route, outcome: Outcome) {
        if let Some(state) = self.routes.get_mut(route) {
            state.since = None;
            state.outcome = Some(outcome);
        }
    }

    /// Forgets the routes no agent needs any more.
    pub(in crate::team) fn retain(&mut self, keep: impl Fn(&Route) -> bool) {
        self.routes.retain(|route, _| keep(route));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(minutes: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + minutes * 60).unwrap()
    }

    #[test]
    fn a_vendor_is_asked_every_five_minutes_and_fifteen_after_a_failure() {
        let mut cadence = Cadence::default();
        let route = Route::Vendor(Vendor::Kimi);
        let key = Some(Fingerprint::of(b"file"));
        assert!(cadence.is_due(&route, key, at(0)));
        assert!(cadence.begin(&route, key, at(0)));
        assert!(!cadence.begin(&route, key, at(0)), "one at a time");
        assert!(!cadence.is_due(&route, key, at(1)), "under way");
        cadence.end(&route, Outcome::Read);
        assert!(!cadence.is_due(&route, key, at(4)));
        assert!(cadence.is_due(&route, key, at(5)));
        cadence.begin(&route, key, at(5));
        cadence.end(&route, Outcome::Failed(Failure::Failed));
        assert!(!cadence.is_due(&route, key, at(19)));
        assert!(cadence.is_due(&route, key, at(20)));
    }

    #[test]
    fn a_refused_credential_is_not_asked_again_until_it_changes() {
        let mut cadence = Cadence::default();
        let route = Route::Vendor(Vendor::Gemini);
        let old = Some(Fingerprint::of(b"old"));
        cadence.begin(&route, old, at(0));
        cadence.end(&route, Outcome::Failed(Failure::Denied));
        assert!(!cadence.is_due(&route, old, at(60 * 24)));
        let new = Some(Fingerprint::of(b"new"));
        assert!(
            !cadence.is_due(&route, new, at(1)),
            "a new sign-in waits out the 5 minutes"
        );
        assert!(cadence.is_due(&route, new, at(5)), "and is asked then");
        assert!(
            !cadence.is_due(&route, None, at(5)),
            "nothing to ask with, nothing asked"
        );
        cadence.begin(&route, new, at(5));
        cadence.end(&route, Outcome::Failed(Failure::Failed));
        assert!(!cadence.is_due(&route, new, at(19)), "a failure's wait");
        assert!(
            cadence.is_due(&route, Some(Fingerprint::of(b"newer")), at(10)),
            "a newer sign-in ends the failure's wait, not the 5 minutes"
        );
    }

    #[test]
    fn a_credential_that_changes_every_round_never_shortens_the_five_minutes() {
        let mut cadence = Cadence::default();
        let route = Route::Vendor(Vendor::Qoder);
        let mut asked = 0;
        for minute in 0_i64..30 {
            let credential = Some(Fingerprint::of(&minute.to_le_bytes()));
            if cadence.looks_at_credential(&route, at(minute))
                && cadence.is_due(&route, credential, at(minute))
                && cadence.begin(&route, credential, at(minute))
            {
                cadence.end(&route, Outcome::Read);
                asked += 1;
            }
        }
        assert_eq!(asked, 6, "once every 5 minutes in half an hour");
    }

    #[test]
    fn a_vendors_credential_is_looked_at_no_more_often_than_it_is_read() {
        let mut cadence = Cadence::default();
        let route = Route::Vendor(Vendor::Qoder);
        assert!(cadence.looks_at_credential(&route, at(0)));
        assert!(
            !cadence.looks_at_credential(&route, at(1)),
            "nothing signed in a minute ago"
        );
        assert!(cadence.looks_at_credential(&route, at(5)));
        cadence.begin(&route, Some(Fingerprint::of(b"a")), at(5));
        assert!(!cadence.looks_at_credential(&route, at(6)), "under way");
        cadence.end(&route, Outcome::Failed(Failure::Denied));
        assert!(!cadence.looks_at_credential(&route, at(9)));
        assert!(
            cadence.looks_at_credential(&route, at(10)),
            "refused: looked at every 5 minutes for a new sign-in"
        );
    }

    #[test]
    fn a_lost_read_stops_counting_as_under_way() {
        let mut cadence = Cadence::default();
        let route = Route::ClaudeUsage(PathBuf::from("/bin/claude"));
        cadence.begin(&route, None, at(0));
        assert!(!cadence.begin(&route, None, at(1)));
        assert!(cadence.begin(&route, None, at(5)));
        cadence.retain(|_| false);
        assert!(cadence.begin(&route, None, at(6)), "forgotten");
    }
}
