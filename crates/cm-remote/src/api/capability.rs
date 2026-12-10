use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::error::ApiError;

/// One switch the person at the computer sets for each phone in its settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PhoneCapability {
    /// See the accounts and conversations, and follow them. Sending and answering need it too.
    View,
    /// Send messages, stop a turn, switch a mode or a model, start conversations and accounts.
    Send,
    /// Answer permission requests, questions and plans, and let Claude go on without asking
    /// (`acceptEdits`, `auto`, `bypass`): there no permission request is left to answer.
    Answer,
    /// Let Claude run commands without asking: switch a conversation to, start one in or keep
    /// one going in `auto`, `bypass` or a mode this version does not know, and answer a card in
    /// a way that keeps applying. Those modes need the switch to answer as well. `acceptEdits`
    /// does not need it.
    FullAccess,
    /// Start and stop the account's Linux from the phone. Stopping ends what runs there, so it
    /// is a switch of its own, off until the person turns it on; it needs the switch to send.
    StartStop,
    /// See a conversation's terminal, press keys in it and paste text into it
    /// (`chatTerminal.*`), and move a permission card to it. One can do there anything full
    /// access allows and more (run any command, switch to `bypass`), so it builds on full access:
    /// the computer keeps it off while full access is. Only a phone given
    /// [`PhoneFeature::ChatTerminal`](super::PhoneFeature::ChatTerminal) is told of it.
    ChatTerminal,
    /// One a newer computer added.
    #[serde(other)]
    Unknown,
}

/// What one phone may do. A newly paired phone gets [`PhoneCapabilities::default`]: view, send
/// and answer, but not full access.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PhoneCapabilities(BTreeSet<PhoneCapability>);

impl PhoneCapabilities {
    pub fn none() -> Self {
        Self(BTreeSet::new())
    }

    pub fn all() -> Self {
        Self::of(&[
            PhoneCapability::View,
            PhoneCapability::Send,
            PhoneCapability::Answer,
            PhoneCapability::FullAccess,
            PhoneCapability::StartStop,
            PhoneCapability::ChatTerminal,
        ])
    }

    pub fn of(capabilities: &[PhoneCapability]) -> Self {
        capabilities
            .iter()
            .fold(Self::none(), |set, capability| set.with(*capability))
    }

    pub fn with(mut self, capability: PhoneCapability) -> Self {
        if capability != PhoneCapability::Unknown {
            self.0.insert(capability);
        }
        self
    }

    pub fn without(mut self, capability: PhoneCapability) -> Self {
        self.0.remove(&capability);
        self
    }

    pub fn contains(&self, capability: PhoneCapability) -> bool {
        capability != PhoneCapability::Unknown && self.0.contains(&capability)
    }

    /// The first of `required` this phone lacks.
    pub fn missing(&self, required: &[PhoneCapability]) -> Option<PhoneCapability> {
        required
            .iter()
            .copied()
            .find(|capability| !self.contains(*capability))
    }

    /// Refuses as the dispatcher does when this phone lacks one of `required`.
    pub fn require(&self, required: &[PhoneCapability]) -> Result<(), ApiError> {
        match self.missing(required) {
            Some(capability) => Err(ApiError::NotAllowed { capability }),
            None => Ok(()),
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = PhoneCapability> + '_ {
        self.0
            .iter()
            .copied()
            .filter(|capability| *capability != PhoneCapability::Unknown)
    }
}

impl Default for PhoneCapabilities {
    fn default() -> Self {
        Self::of(&[
            PhoneCapability::View,
            PhoneCapability::Send,
            PhoneCapability::Answer,
        ])
    }
}

// Sending and answering act on what the phone is shown, so each needs view first.
pub(crate) const SEND: &[PhoneCapability] = &[PhoneCapability::View, PhoneCapability::Send];
pub(crate) const ANSWER: &[PhoneCapability] = &[PhoneCapability::View, PhoneCapability::Answer];
/// Where Claude changes files without asking (`acceptEdits`), the switch to answer as well: in
/// that mode it may rewrite the project's own settings and hooks, which no answer then guards.
pub(crate) const SEND_AND_ANSWER: &[PhoneCapability] = &[
    PhoneCapability::View,
    PhoneCapability::Send,
    PhoneCapability::Answer,
];
/// Where Claude runs commands without asking, full access and, since no permission request is
/// left to answer there, the switch to answer too.
pub(crate) const SEND_AND_ANSWER_WITH_FULL_ACCESS: &[PhoneCapability] = &[
    PhoneCapability::View,
    PhoneCapability::Send,
    PhoneCapability::Answer,
    PhoneCapability::FullAccess,
];
/// Starting and stopping an account: sending, which starting a conversation's account already
/// allows, and the switch of its own.
pub(crate) const START_STOP: &[PhoneCapability] = &[
    PhoneCapability::View,
    PhoneCapability::Send,
    PhoneCapability::StartStop,
];
/// A conversation's terminal: every switch that acts on a conversation, and the terminal's own.
pub(crate) const CHAT_TERMINAL: &[PhoneCapability] = &[
    PhoneCapability::View,
    PhoneCapability::Send,
    PhoneCapability::Answer,
    PhoneCapability::FullAccess,
    PhoneCapability::ChatTerminal,
];
pub(crate) const ANSWER_WITH_FULL_ACCESS: &[PhoneCapability] = &[
    PhoneCapability::View,
    PhoneCapability::Answer,
    PhoneCapability::FullAccess,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_phone_may_view_send_and_answer_but_not_use_full_access() {
        let granted = PhoneCapabilities::default();
        assert!(granted.contains(PhoneCapability::View));
        assert!(granted.contains(PhoneCapability::Send));
        assert!(granted.contains(PhoneCapability::Answer));
        assert!(!granted.contains(PhoneCapability::FullAccess));
        assert_eq!(
            granted.missing(SEND_AND_ANSWER_WITH_FULL_ACCESS),
            Some(PhoneCapability::FullAccess)
        );
        assert_eq!(granted.missing(SEND), None);
    }

    #[test]
    fn sending_and_answering_need_view_first() {
        let blind = PhoneCapabilities::all().without(PhoneCapability::View);
        for needed in [
            SEND,
            ANSWER,
            SEND_AND_ANSWER,
            SEND_AND_ANSWER_WITH_FULL_ACCESS,
            ANSWER_WITH_FULL_ACCESS,
            CHAT_TERMINAL,
        ] {
            assert_eq!(needed.first(), Some(&PhoneCapability::View));
            assert_eq!(blind.missing(needed), Some(PhoneCapability::View));
        }
    }

    #[test]
    fn never_claims_an_unknown_capability() {
        let granted: PhoneCapabilities =
            serde_json::from_str(r#"["view","teleport","fullAccess"]"#).unwrap();
        assert!(!granted.contains(PhoneCapability::Unknown));
        assert_eq!(
            granted.iter().collect::<Vec<_>>(),
            [PhoneCapability::View, PhoneCapability::FullAccess]
        );
        assert_eq!(
            PhoneCapabilities::none().with(PhoneCapability::Unknown),
            PhoneCapabilities::none()
        );
        assert_eq!(
            PhoneCapabilities::all().without(PhoneCapability::Send),
            PhoneCapabilities::of(&[
                PhoneCapability::View,
                PhoneCapability::Answer,
                PhoneCapability::FullAccess,
                PhoneCapability::StartStop,
                PhoneCapability::ChatTerminal,
            ])
        );
    }

    #[test]
    fn the_terminal_needs_every_switch_that_acts_and_its_own() {
        assert!(!PhoneCapabilities::default().contains(PhoneCapability::ChatTerminal));
        let without_full_access = PhoneCapabilities::all().without(PhoneCapability::FullAccess);
        assert_eq!(
            without_full_access.missing(CHAT_TERMINAL),
            Some(PhoneCapability::FullAccess)
        );
        let full_access = PhoneCapabilities::default().with(PhoneCapability::FullAccess);
        assert_eq!(
            full_access.missing(CHAT_TERMINAL),
            Some(PhoneCapability::ChatTerminal)
        );
        assert_eq!(
            serde_json::to_value(PhoneCapability::ChatTerminal).unwrap(),
            "chatTerminal"
        );
    }

    #[test]
    fn a_new_phone_may_not_start_or_stop_accounts() {
        assert!(!PhoneCapabilities::default().contains(PhoneCapability::StartStop));
        assert_eq!(
            PhoneCapabilities::default().missing(START_STOP),
            Some(PhoneCapability::StartStop)
        );
        let stop_only = PhoneCapabilities::of(&[PhoneCapability::View, PhoneCapability::StartStop]);
        assert_eq!(stop_only.missing(START_STOP), Some(PhoneCapability::Send));
        assert_eq!(
            serde_json::to_value(PhoneCapability::StartStop).unwrap(),
            "startStop"
        );
    }
}
