//! The iPhones' Live Activity from this computer's side (`docs/daemon-chat/remote.md`,
//! 鎖定畫面的即時動態): what works here ([`inputs`], over one stretch of work in [`stretch`]),
//! one summary per phone ([`build`]) that says of a need only what that phone's notification
//! did ([`cards`]), when to send ([`pace`], for each [`Audience`] in its own [`track`]) and the
//! server's call ([`send`]); and what rings on it before its notification goes ([`alert`]). The
//! subsystem's task drives it (`actor/live.rs`); everything here is plain state.

pub(crate) mod alert;
pub(crate) mod build;
pub(crate) mod cards;
pub(crate) mod inputs;
pub(crate) mod pace;
pub(crate) mod send;
pub(crate) mod stretch;
#[cfg(test)]
mod tests;
pub(crate) mod track;

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use cm_remote::DeviceId;
use tokio::time::Instant;

use self::alert::Alerts;
use self::cards::LiveCards;
use self::track::Track;
use crate::remote::secrets::PhoneId;

/// Nothing goes for this long once the server says it has no such path: it is older.
pub(crate) const UNSUPPORTED_FOR: Duration = Duration::from_secs(6 * 60 * 60);
/// Nor once it says another computer sent with this computer's id.
pub(crate) const TAKEN_FOR: Duration = Duration::from_secs(10 * 60);
/// What goes at once in a minute; what is over goes in its turn.
const HURRIED_A_MINUTE: usize = 16;
const MINUTE: Duration = Duration::from_secs(60);

/// Whom a summary is for: the two are told of what needs the person at their own pace and in
/// their own order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Audience {
    /// A phone without `quickApprove`: a goal's need before a conversation's, and in a goal what
    /// waited the longest.
    Usual,
    /// One given it: what came to need the person last comes first, as its notification goes, so
    /// that the Live Activity may ring for just that.
    Quick,
}

impl Audience {
    pub(crate) const ALL: [Self; 2] = [Self::Usual, Self::Quick];
}

#[derive(Default)]
pub(crate) struct Live {
    pub(crate) cards: LiveCards,
    pub(crate) alerts: Alerts,
    pub(crate) usual: Track,
    pub(crate) quick: Track,
    /// The server said that it hurries a phone's activity along when asked to.
    pub(crate) knows_hurry: bool,
    /// When submissions went in the last minute.
    submitted: VecDeque<Instant>,
    seq: u64,
    /// Phones removed since: the server is to drop this computer's summary for each.
    pub(crate) removed: Vec<DeviceId>,
    /// Refusals since the daemon started, by the server's code.
    pub(crate) refused: HashMap<&'static str, u32>,
}

impl Live {
    pub(crate) fn track(&self, audience: Audience) -> &Track {
        match audience {
            Audience::Usual => &self.usual,
            Audience::Quick => &self.quick,
        }
    }

    pub(crate) fn track_mut(&mut self, audience: Audience) -> &mut Track {
        match audience {
            Audience::Usual => &mut self.usual,
            Audience::Quick => &mut self.quick,
        }
    }

    /// Something changed: look again soon.
    pub(crate) fn poke(&mut self, now: Instant) {
        self.usual.poke(now);
        self.quick.poke(now);
    }

    /// Something changed that goes at once.
    pub(crate) fn force(&mut self, now: Instant) {
        self.usual.force(now);
        self.quick.force(now);
    }

    pub(crate) fn removed(&mut self, device: DeviceId, now: Instant) {
        self.removed.push(device);
        self.usual.look_at(now);
    }

    /// The first phone given `quickApprove` hears of the same stretch of work the others do; once
    /// there is none, nothing of theirs is kept.
    pub(crate) fn has_quick(&mut self, is_there: bool) {
        if !is_there {
            self.quick.end();
        } else if !self.quick.is_on {
            self.quick.begin_as(&self.usual);
        }
    }

    /// Every pairing ended: the server clears the phones itself. Only the count goes on.
    pub(crate) fn reset(&mut self) {
        *self = Self {
            seq: self.seq,
            ..Self::default()
        };
    }

    pub(crate) fn forget(&mut self, phone: PhoneId) {
        self.cards.forget(phone);
        self.alerts.forget(phone);
        self.moved(phone);
    }

    /// The phone hears of another audience's summaries from now on, or of none.
    pub(crate) fn moved(&mut self, phone: PhoneId) {
        self.usual.forget(phone);
        self.quick.forget(phone);
    }

    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        let looks = [self.usual.next_deadline(), self.quick_deadline()];
        looks.into_iter().flatten().min()
    }

    /// While the server is yet to say whether it alerted a phone nothing else goes to it: what
    /// came after would overtake that.
    fn quick_deadline(&self) -> Option<Instant> {
        (!self.alerts.is_asking())
            .then(|| self.quick.next_deadline())
            .flatten()
    }

    pub(crate) fn is_due(&self, audience: Audience, now: Instant) -> bool {
        let at = match audience {
            Audience::Usual => self.usual.next_deadline(),
            Audience::Quick => self.quick_deadline(),
        };
        at.is_some_and(|at| at <= now)
    }

    /// Nothing more goes until `until`.
    pub(crate) fn block(&mut self, until: Instant) {
        self.usual.pace.block(until);
        self.quick.pace.block(until);
    }

    /// Whether something may go at once: the server takes only so many in a minute.
    pub(crate) fn may_hurry(&self, now: Instant) -> bool {
        let lately = self
            .submitted
            .iter()
            .filter(|at| now.saturating_duration_since(**at) < MINUTE);
        lately.count() < HURRIED_A_MINUTE
    }

    /// The next submission's number: always above the last, and the time in milliseconds when
    /// that is higher, so that a restarted daemon still counts up.
    pub(crate) fn next_seq(&mut self, now: Instant, wall_millis: u64) -> u64 {
        self.submitted
            .retain(|at| now.saturating_duration_since(*at) < MINUTE);
        self.submitted.push_back(now);
        self.seq = self.seq.saturating_add(1).max(wall_millis);
        self.seq
    }
}
