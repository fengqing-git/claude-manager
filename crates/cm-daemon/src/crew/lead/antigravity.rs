//! What differs where a goal's 駕駛員 is an account's Antigravity, before it runs: what keeps it
//! from taking a goal, and how many of its account's conversations run at once.

use cm_model::Provider;
use cm_proto::{CrewGoalWaitReason, CrewProblem, ProviderSignIn};

use super::pick::{Blocked, Lead};
use super::run::Command;
use super::{Leads, lock};
use crate::crew::engine::{Unfit, account_antigravity};
use crate::daemon::Daemon;

/// What only the person ends, as its account knows it.
pub(super) fn known(daemon: &Daemon, lead: &Lead) -> Option<Unfit> {
    let status = daemon.antigravity.status(lead.account);
    account_antigravity::known_problem(status.as_ref())
}

/// Nobody is signed in, said as such; anything else as it is, whose words say what to do.
fn blocked_by(daemon: &Daemon, lead: &Lead, unfit: Unfit) -> Blocked {
    let status = daemon.antigravity.status(lead.account);
    let has_key =
        status.is_some_and(|status| matches!(status.sign_in, ProviderSignIn::ApiKey { .. }));
    if unfit.problem == CrewProblem::SignedOut && !has_key {
        return Blocked::because(CrewGoalWaitReason::SignedOut);
    }
    let mut blocked = Blocked::because(CrewGoalWaitReason::Unavailable);
    blocked.detail = Some(unfit.detail).filter(|detail| !detail.is_empty());
    blocked
}

impl Leads {
    /// A lead's turn is over, which may leave a place in its account: the goals that wait for one
    /// look for it.
    pub(super) fn wake_line(&self) {
        for slot in self.slots().values() {
            let is_in_line = {
                let waiting = lock(&slot.waiting);
                let waiting = waiting.as_ref().and_then(Option::as_ref);
                waiting.is_some_and(|waiting| waiting.reason == CrewGoalWaitReason::Chats)
            };
            if is_in_line {
                slot.send(Command::Recheck);
            }
        }
    }

    /// What keeps `lead`, an account's Antigravity, from taking a goal now, but for its usage
    /// and its folder; none for any other lead.
    pub(super) fn antigravity_blocked(&self, daemon: &Daemon, lead: &Lead) -> Option<Blocked> {
        if lead.provider != Provider::Antigravity {
            return None;
        }
        let down = known(daemon, lead).or_else(|| self.core.turned_down(&lead.worker()));
        if let Some(unfit) = down {
            return Some(blocked_by(daemon, lead, unfit));
        }
        let status = daemon.antigravity.status(lead.account)?;
        let places = account_antigravity::places_of(&status, &daemon.chat.lives(), lead.account);
        (places.at_work.len() >= places.limit).then(|| Blocked::because(CrewGoalWaitReason::Chats))
    }
}
