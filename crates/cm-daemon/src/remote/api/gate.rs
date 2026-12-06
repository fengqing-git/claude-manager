//! The computer's own checks on what a phone asks, after `cm_remote`'s dispatcher has read the
//! request and checked the phone's switches against what the request alone shows. These need
//! what only the computer knows: the conversation's mode as it stands, the cards that wait and
//! what they offer, the queue, the models, and what a notification showed the phone.
//!
//! What a mode or an answer needs of the switches is `cm_remote`'s rule, shared with the phone
//! (`check_in_mode`, `check_start_mode`, `mode_needs_full_access`, `mode_needs_answer`): this
//! file only says which mode the conversation is in now, and checks what only the computer can,
//! with the switches as they are when the work runs.

use cm_chat_proto::{
    Card, CardAnswer, CardAsk, ChatAction, ChatCommand, PermissionDecision, PermissionModeId,
    PlanDecision, QuestionAnswer,
};
use cm_remote::api::{
    ApiError, Method, Missing, PhoneCapabilities, SeenDigest, check_in_mode, check_start_mode,
    limits, mode_needs_answer, mode_needs_full_access,
};
use sha2::{Digest, Sha256};

use super::chats::{ChatState, Checked};
use super::notes::Notified;

/// What a phone's action counts as in the audit log, by its code there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Send,
    Stop,
    Answer,
    SetMode,
    FullAccess,
    SetModel,
    StartChat,
    /// Took a conversation up again (`chat.resume`).
    ResumeChat,
    StartAccount,
    StopAccount,
    Unqueue,
    /// In 協作: spoke to 監工 or a member.
    CrewSend,
    CrewStartGoal,
    CrewAnswer,
    CrewStop,
    CrewPause,
    CrewResume,
    /// Held a member, or let it go on.
    CrewHold,
    /// Opened, renamed or archived a goal.
    CrewGoal,
    CrewLand,
    CrewMove,
    CrewMerge,
    CrewClose,
    /// Made, changed or deleted a project, or wrote its handbook.
    CrewProject,
    /// Let an account use a folder.
    CrewFolder,
    /// Added, changed, moved or removed a member card.
    CrewMember,
    /// Had a resting worker tried again.
    CrewRest,
    /// Applied or dismissed a lineup.
    CrewLineup,
    /// In an account's list: gave a conversation a title, or took it away.
    RenameChat,
    PinChat,
    /// Moved a project, or put the projects back in order of activity.
    ArrangeProjects,
    DeleteChat,
}

impl Action {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Send => "send",
            Self::Stop => "stop",
            Self::Answer => "answer",
            Self::SetMode => "setMode",
            Self::FullAccess => "fullAccess",
            Self::SetModel => "setModel",
            Self::StartChat => "startChat",
            Self::ResumeChat => "resumeChat",
            Self::StartAccount => "startAccount",
            Self::StopAccount => "stopAccount",
            Self::Unqueue => "unqueue",
            Self::CrewSend => "crewSend",
            Self::CrewStartGoal => "crewStartGoal",
            Self::CrewAnswer => "crewAnswer",
            Self::CrewStop => "crewStop",
            Self::CrewPause => "crewPause",
            Self::CrewResume => "crewResume",
            Self::CrewHold => "crewHold",
            Self::CrewGoal => "crewGoal",
            Self::CrewLand => "crewLand",
            Self::CrewMove => "crewMove",
            Self::CrewMerge => "crewMerge",
            Self::CrewClose => "crewClose",
            Self::CrewProject => "crewProject",
            Self::CrewFolder => "crewFolder",
            Self::CrewMember => "crewMember",
            Self::CrewRest => "crewRest",
            Self::CrewLineup => "crewLineup",
            Self::RenameChat => "renameChat",
            Self::PinChat => "pinChat",
            Self::ArrangeProjects => "arrangeProjects",
            Self::DeleteChat => "deleteChat",
        }
    }

    pub(crate) fn of_command(action: &ChatAction) -> Option<Self> {
        Some(match action {
            ChatAction::Send { .. } => Self::Send,
            ChatAction::Stop => Self::Stop,
            ChatAction::Answer { .. } => Self::Answer,
            ChatAction::SetMode { mode, .. } if mode_needs_full_access(*mode) => Self::FullAccess,
            ChatAction::SetMode { .. } => Self::SetMode,
            ChatAction::SetModel { .. } => Self::SetModel,
            ChatAction::Unqueue { .. } => Self::Unqueue,
            ChatAction::SetEffort { .. } | ChatAction::Retry => return None,
        })
    }
}

/// The mode to check a command against: the more demanding of the one the conversation works in
/// and one it is switching to. Not live, or not known yet, it may be any.
pub(crate) fn mode_now(state: Option<&ChatState>) -> PermissionModeId {
    let Some(state) = state else {
        return PermissionModeId::Unknown;
    };
    let current = state.controls.mode.unwrap_or(PermissionModeId::Unknown);
    match state
        .controls
        .switching
        .as_ref()
        .and_then(|switching| switching.mode)
    {
        Some(switching) if demand(switching) > demand(current) => switching,
        _ => current,
    }
}

/// How much of the phone's switches a mode asks for, as the shared rule says: full access comes
/// with the switch to answer, so it asks for more than the switch to answer alone.
fn demand(mode: PermissionModeId) -> u8 {
    if mode_needs_full_access(mode) {
        2
    } else if mode_needs_answer(mode) {
        1
    } else {
        0
    }
}

/// Where the conversation stood for the check of `command`, for the service to carry it out
/// only while it still stands so: the mode and the switch under way, and the card answered.
pub(crate) fn checked_as(state: Option<&ChatState>, command: &ChatCommand) -> Checked {
    let controls = state.map(|state| &state.controls);
    Checked {
        mode: controls.and_then(|controls| controls.mode),
        switching_to: controls
            .and_then(|controls| controls.switching.as_ref())
            .and_then(|switching| switching.mode),
        card: match &command.action {
            ChatAction::Answer { card, .. } => state
                .and_then(|state| state.waiting(card))
                .map(|waiting| waiting.card.ask.clone()),
            _ => None,
        },
    }
}

/// A conversation of 協作's, whatever mode it is in, sets others to work that run commands without
/// asking: it is commanded as one in full access.
pub(crate) fn check_crews(
    capabilities: &PhoneCapabilities,
    action: &ChatAction,
) -> Result<(), ApiError> {
    check_in_mode(action, PermissionModeId::Bypass, capabilities)
}

/// What `method` needs, against the switches as they are now rather than when it was read.
pub(crate) fn still_allowed(
    capabilities: &PhoneCapabilities,
    method: Method,
) -> Result<(), ApiError> {
    capabilities.require(method.capabilities())
}

fn invalid(field: &str) -> ApiError {
    ApiError::Invalid {
        field: field.to_owned(),
    }
}

fn unsupported(what: &str) -> ApiError {
    ApiError::Unsupported {
        what: what.to_owned(),
    }
}

/// What identifies a card's content: its id and everything it asks. A notification records it,
/// and an answer is checked against it, so that an answer never lands on another card that took
/// the same id (the bridge numbers its requests from 1 on every start).
pub(crate) fn card_digest(id: &str, card: &Card) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"cm-card v1\0");
    hash.update(id.as_bytes());
    hash.update([0]);
    hash.update(serde_json::to_vec(&card.ask).unwrap_or_default());
    hash.finalize().into()
}

/// Checks `command` against the conversation as it stands (`None` when it is not live), the
/// phone's switches now, and what a notification showed the phone of the card it answers:
/// `notified` as this computer recorded it, `seen` as the phone says it showed it, when it does.
pub(crate) fn check_command(
    capabilities: &PhoneCapabilities,
    state: Option<&ChatState>,
    notified: Option<&Notified>,
    seen: Option<SeenDigest>,
    command: &ChatCommand,
) -> Result<(), ApiError> {
    check_in_mode(&command.action, mode_now(state), capabilities)?;
    let live = || {
        state.ok_or(ApiError::NotFound {
            what: Missing::Conversation,
        })
    };
    match &command.action {
        ChatAction::Send { .. } | ChatAction::Stop => Ok(()),
        ChatAction::SetModel { model } => {
            if live()?
                .controls
                .models
                .iter()
                .any(|offered| offered.id == *model)
            {
                Ok(())
            } else {
                Err(unsupported("model"))
            }
        }
        ChatAction::SetMode { mode, .. } => {
            if *mode == PermissionModeId::Unknown || !live()?.controls.modes.contains(mode) {
                Err(unsupported("mode"))
            } else {
                Ok(())
            }
        }
        ChatAction::Answer { card, answer } => {
            let state = state.ok_or(ApiError::NotFound {
                what: Missing::Card,
            })?;
            check_answer(state, notified, seen, card, answer)
        }
        // The answer is the message's only copy: one a phone could not take back whole stays in
        // the queue.
        ChatAction::Unqueue {
            entry,
            is_back_to_box: true,
        } => {
            let queued = live()?
                .queued
                .iter()
                .find(|queued| queued.id == *entry)
                .ok_or(ApiError::NotFound {
                    what: Missing::Item,
                })?;
            if limits::withdrawal_fits(&queued.text, &queued.images) {
                Ok(())
            } else {
                Err(ApiError::TooLarge {
                    field: "text".to_owned(),
                    limit: u64::try_from(limits::MAX_BODY_BYTES).unwrap_or(u64::MAX),
                })
            }
        }
        ChatAction::Unqueue { .. } => Err(unsupported("unqueue")),
        ChatAction::SetEffort { .. } => Err(unsupported("setEffort")),
        ChatAction::Retry => Err(unsupported("retry")),
    }
}

fn check_answer(
    state: &ChatState,
    notified: Option<&Notified>,
    seen: Option<SeenDigest>,
    card: &str,
    answer: &CardAnswer,
) -> Result<(), ApiError> {
    let Some(waiting) = state.waiting(card) else {
        // Answered first elsewhere, or no longer asked: the service changes nothing and says how
        // it stands, and who answered.
        if state.is_settled(card) {
            return Ok(());
        }
        return Err(ApiError::NotFound {
            what: Missing::Card,
        });
    };
    if !waiting.card.ask.is_answerable_away() {
        return Err(unsupported("card"));
    }
    // A card this phone was notified of is answered only as it was then, however the phone
    // came to answer it; the service holds it to the card as checked here.
    if let Some(notified) = notified {
        let came_after = waiting.since.is_some_and(|since| since > notified.at);
        if came_after || card_digest(card, &waiting.card) != notified.digest {
            return Err(invalid("seen"));
        }
    }
    // An answer given on a notification lands only when that is the one this computer sent.
    if let Some(seen) = seen
        && notified.is_none_or(|notified| notified.shown != seen)
    {
        return Err(invalid("seen"));
    }
    match (&waiting.card.ask, answer) {
        (
            CardAsk::Permission { options, .. },
            CardAnswer::Permission {
                decision, option, ..
            },
        ) => {
            if *decision == PermissionDecision::Unknown {
                return Err(invalid("decision"));
            }
            match option {
                Some(_) if *decision == PermissionDecision::Deny => Err(invalid("option")),
                Some(index) if !options.iter().any(|offered| offered.index == *index) => {
                    Err(invalid("option"))
                }
                _ => Ok(()),
            }
        }
        (
            CardAsk::Question { questions },
            CardAnswer::Question {
                answers,
                is_skipped,
            },
        ) => {
            // Skipping a card whole is the desktop's (`Capability::SkipQuestions`).
            if *is_skipped {
                return Err(invalid("isSkipped"));
            }
            if answers.len() != questions.len() {
                return Err(invalid("answers"));
            }
            for (question, answer) in questions.iter().zip(answers) {
                check_question(question, answer)?;
            }
            Ok(())
        }
        (CardAsk::PlanReview { then, .. }, CardAnswer::Plan { decision }) => match decision {
            PlanDecision::Approve { then: mode } => {
                if *mode == PermissionModeId::Unknown || !then.contains(mode) {
                    Err(invalid("then"))
                } else {
                    Ok(())
                }
            }
            PlanDecision::KeepPlanning { .. } => Ok(()),
            PlanDecision::Unknown => Err(invalid("decision")),
        },
        _ => Err(invalid("answer")),
    }
}

fn check_question(
    question: &cm_chat_proto::Question,
    answer: &QuestionAnswer,
) -> Result<(), ApiError> {
    let is_offered = answer
        .labels
        .iter()
        .all(|label| question.options.iter().any(|option| option.label == *label));
    let has_other = answer
        .other
        .as_deref()
        .is_some_and(|other| !other.trim().is_empty());
    if !is_offered || (!question.is_multi && answer.labels.len() > 1) {
        return Err(invalid("labels"));
    }
    if answer.labels.is_empty() && !has_other {
        return Err(invalid("answers"));
    }
    Ok(())
}

/// Checks a new conversation's mode and model: `mode` is the one it will start in, `models`
/// those the account offers (`None` when the computer does not know them, and then only the
/// default is taken).
pub(crate) fn check_start(
    capabilities: &PhoneCapabilities,
    mode: PermissionModeId,
    model: Option<&str>,
    models: Option<&[String]>,
) -> Result<(), ApiError> {
    check_start_mode(mode, capabilities)?;
    if mode == PermissionModeId::Unknown {
        return Err(unsupported("mode"));
    }
    if let Some(model) = model {
        let is_offered = models.is_some_and(|models| models.iter().any(|offered| offered == model));
        if !is_offered {
            return Err(unsupported("model"));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "gate_tests.rs"]
mod tests;
