//! The accounts whose agents that are kept the general way wait for the person: the sign-in is
//! over, the provider switched them off, or takes the key no more. One that nobody signed in to
//! yet has no card.

use std::collections::HashMap;
use std::sync::Arc;

use cm_model::{InstanceId, Provider};
use cm_proto::{DeskNoticeEnd, ProviderProblem, ProviderSignIn, ProviderStatus};
use jiff::Timestamp;

use crate::desk_notices::NoticeWindow;
use crate::desk_notices::card::Owner;
use crate::desk_notices::chats::sign_in;
use crate::desk_notices::stopped::{Stop, cards_of, stopped};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stands {
    Works,
    /// Nobody is signed in, and nobody is asked to.
    Unused,
    SignInEnded,
    Stopped(Stop),
}

pub(super) struct Follower {
    window: Arc<NoticeWindow>,
    /// How each was told last: neither whose it is nor the provider's words, which may be others
    /// each time it refuses. None before anything was said of it.
    told: HashMap<(InstanceId, Provider), Option<Stands>>,
}

impl Follower {
    pub(super) fn new(window: Arc<NoticeWindow>) -> Self {
        Self {
            window,
            told: HashMap::new(),
        }
    }

    /// `all` are those the account has now.
    pub(super) fn status(&mut self, id: InstanceId, all: &[ProviderStatus]) {
        for status in all {
            self.one(id, status);
        }
        let mut gone = Vec::new();
        self.told.retain(|(account, provider), _| {
            let is_gone = *account == id && all.iter().all(|status| status.provider != *provider);
            if is_gone {
                gone.push(*provider);
            }
            !is_gone
        });
        for provider in gone {
            self.over(id, provider);
        }
    }

    fn one(&mut self, id: InstanceId, status: &ProviderStatus) {
        let provider = status.provider;
        let last = self.told.entry((id, provider)).or_default();
        // Nothing is said of it: it stands as it was told before.
        let Some((now, since)) = stands(status) else {
            return;
        };
        if last.replace(now) == Some(now) {
            return;
        }
        let owner = Owner::AccountProvider(id, provider);
        let card = match now {
            Stands::Works => return self.over(id, provider),
            Stands::Unused => return self.window.clear(&owner, DeskNoticeEnd::Over),
            Stands::SignInEnded => sign_in(id, provider, since, None),
            Stands::Stopped(stop) => stopped(id, provider, stop, since),
        };
        self.window.set(&owner, vec![card], |_| DeskNoticeEnd::Over);
    }

    /// Whoever said that the account's agent waits for the person, it does not any more.
    fn over(&self, id: InstanceId, provider: Provider) {
        self.window.change(|stack, _| {
            for card in cards_of(id, provider) {
                stack.over(&card);
            }
        });
    }
}

/// And since when, as far as that is known.
fn stands(status: &ProviderStatus) -> Option<(Stands, Timestamp)> {
    if let Some((stop, since)) = status.problem.as_ref().and_then(Stop::of) {
        return Some((Stands::Stopped(stop), since));
    }
    if status.problem == Some(ProviderProblem::Unknown) {
        return None;
    }
    let stands = match status.sign_in {
        ProviderSignIn::Unread | ProviderSignIn::Unknown => return None,
        ProviderSignIn::SignedOut | ProviderSignIn::LeftBehind => Stands::Unused,
        ProviderSignIn::ApiKey { .. } | ProviderSignIn::Account { .. } => Stands::Works,
        ProviderSignIn::Ended { .. } => Stands::SignInEnded,
    };
    Some((stands, Timestamp::now()))
}

#[cfg(test)]
#[path = "providers_tests.rs"]
mod tests;
