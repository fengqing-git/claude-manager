//! What this computer serves of the phone's second contract version (remote.md, 第二期契約), in
//! one place: the methods it does not serve yet, which `computer.get` leaves out and which answer
//! `unsupported{notYet}`, and the chat capabilities and features it gives a phone that asks.
//!
//! The part that serves a group takes its methods out of `NOT_YET` and adds what it gives to
//! `CAPABILITIES` or `FEATURES`, keeping the comment lines, so that parts done apart merge
//! cleanly.

use cm_chat_proto::Capability;
use cm_remote::api::{ApiError, Method, NOT_YET as NOT_YET_WORD, PhoneFeature};

const NOT_YET: &[Method] = &[
    // Seeing a conversation whole (P1).
    // Doing more in a conversation (P2).
    // 協作 (P4): served.
];

/// The chat contract's capabilities beyond version 1 this computer gives a phone that asks.
pub(crate) const CAPABILITIES: &[Capability] = &[
    // Seeing a conversation whole (P1): `FullItems`.
    Capability::FullItems,
    // Doing more in a conversation (P2): `SlashCommands`, `SkipQuestions`, `Retry`,
    // `UnqueueDrop`, `Effort`, `WorktreeStart`.
    Capability::SlashCommands,
    Capability::SkipQuestions,
    Capability::Retry,
    Capability::UnqueueDrop,
    Capability::Effort,
    Capability::WorktreeStart,
    // Sub-sessions (P3): `SubSessions`.
    Capability::SubSessions,
];

/// The features of `computer.get` this computer gives a phone that asks.
pub(crate) const FEATURES: &[PhoneFeature] = &[
    // 協作 (P4): `Crew2`.
    PhoneFeature::Crew2,
];

pub(crate) fn serves(method: Method) -> bool {
    !NOT_YET.contains(&method)
}

/// The answer to a method this computer does not serve yet.
pub(crate) fn not_yet() -> ApiError {
    ApiError::Unsupported {
        what: NOT_YET_WORD.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serves_every_method_of_the_first_version_and_none_it_has_not_built() {
        for method in [
            Method::GetComputer,
            Method::Command,
            Method::StartInProject,
            Method::CrewOverview,
            Method::CrewInbox,
            Method::CleanCrewOldWorktrees,
        ] {
            assert!(serves(method), "{method:?}");
        }
        for method in [
            Method::ChatSetting,
            Method::StopChatTask,
            Method::ChatFiles,
            Method::BranchChat,
            Method::EndChat,
            Method::ListWorktrees,
            Method::WorktreeStatus,
            Method::RemoveWorktree,
        ] {
            assert!(serves(method), "{method:?}");
        }
        assert!(
            NOT_YET.is_empty(),
            "every method of the second version is built"
        );
        assert!(
            CAPABILITIES
                .iter()
                .all(|capability| Capability::PHONE.contains(capability))
        );
    }
}
