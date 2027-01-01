//! An account's agent that its provider lets work no more: one card for the account, whichever of
//! its conversations and members ran into it.

use cm_chat_proto::ProviderTrouble;
use cm_model::{InstanceId, Provider};
use cm_proto::{
    DeskNoticeBody, DeskNoticeGroup, DeskNoticeOpenFor, DeskNoticePlace, DeskNoticeSource,
    ProviderProblem,
};
use jiff::Timestamp;

use super::card::{Card, account};
use super::chats::sign_in_id;
use super::sight::About;
use crate::providers::accounts::is_general;

/// What only the person ends, on the account's page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stop {
    /// The provider switched it off for whoever is signed in.
    Suspended,
    KeyRefused,
}

impl Stop {
    const ALL: [Self; 2] = [Self::Suspended, Self::KeyRefused];

    /// And since when.
    pub(super) fn of(problem: &ProviderProblem) -> Option<(Self, Timestamp)> {
        match problem {
            ProviderProblem::Suspended { at, .. } => Some((Self::Suspended, *at)),
            ProviderProblem::KeyRefused { at, .. } => Some((Self::KeyRefused, *at)),
            ProviderProblem::SettingsBroken { .. } | ProviderProblem::Unknown => None,
        }
    }

    fn trouble(self) -> ProviderTrouble {
        match self {
            Self::Suspended => ProviderTrouble::Suspended,
            Self::KeyRefused => ProviderTrouble::KeyRefused,
        }
    }

    /// What people put away is kept by it.
    fn id(self, instance: InstanceId, provider: Provider) -> String {
        let why = match self {
            Self::Suspended => "suspended",
            Self::KeyRefused => "key_refused",
        };
        format!("{why}:{}:{instance}", provider.as_str())
    }
}

/// Every card that may stand for the sign-in of an account to `provider`. None for Claude and
/// Codex, whose conversations tell of a lost sign-in with the account's own card.
pub(super) fn cards_of(instance: InstanceId, provider: Provider) -> Vec<String> {
    let sign_in = is_general(provider).then(|| sign_in_id(instance, provider));
    let stops = stops_of(instance, provider);
    sign_in.into_iter().chain(stops).collect()
}

/// Those of them that signing in again does not end.
pub(super) fn stops_of(instance: InstanceId, provider: Provider) -> Vec<String> {
    let stops = Stop::ALL.iter().filter(|_| is_general(provider));
    stops.map(|stop| stop.id(instance, provider)).collect()
}

pub(super) fn stopped(
    instance: InstanceId,
    provider: Provider,
    stop: Stop,
    since: Timestamp,
) -> Card {
    let source = DeskNoticeSource {
        account: Some(account(instance)),
        ..DeskNoticeSource::default()
    };
    Card::standing(
        stop.id(instance, provider),
        DeskNoticeGroup::Failed,
        since,
        DeskNoticeBody::ProviderStopped {
            provider,
            problem: stop.trouble(),
        },
        DeskNoticePlace::Account { instance, provider },
    )
    .of(source, About::default())
    .only_in_app(DeskNoticeOpenFor::AppOnly)
}
