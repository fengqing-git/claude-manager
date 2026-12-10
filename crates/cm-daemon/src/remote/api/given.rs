//! What a session of the second contract version (`remote.md`, 第二期契約) asks of a
//! conversation that only the computer checks as the work runs: what its `computer.get` was
//! given, read again, and the slash commands that would leave the conversation waiting in the
//! computer's terminal.

use cm_chat_proto::{Capability, CardAnswer, ChatAction, is_slash_command};
use cm_remote::api::{ApiError, Granted, PhoneFeature, SlashRoute};

use super::slash;

/// What `unsupported` names for a slash command that opens a screen of Claude Code's in the
/// computer's terminal.
pub(crate) const TERMINAL_MENU: &str = "terminalMenu";

fn unsupported(what: &str) -> ApiError {
    ApiError::Unsupported {
        what: what.to_owned(),
    }
}

/// What of `action` this session's `computer.get` must have given, read again as the work runs:
/// the dispatcher read the request with what was given then. Taking a waiting message out for
/// good (`unqueueDrop`) only the computer checks.
pub(crate) fn check_given(given: &Granted, action: &ChatAction) -> Result<(), ApiError> {
    if is_to_terminal(action) && !given.has_feature(PhoneFeature::ChatTerminal) {
        return Err(unsupported("terminal"));
    }
    let needed = match action {
        ChatAction::Send { text, .. } if is_slash_command(text) => Some(Capability::SlashCommands),
        ChatAction::SetEffort { .. } => Some(Capability::Effort),
        ChatAction::Retry => Some(Capability::Retry),
        ChatAction::Unqueue {
            is_back_to_box: false,
            ..
        } => Some(Capability::UnqueueDrop),
        ChatAction::Answer {
            answer: CardAnswer::Question {
                is_skipped: true, ..
            },
            ..
        } => Some(Capability::SkipQuestions),
        ChatAction::Answer {
            answer: CardAnswer::SubSession { .. },
            ..
        } => Some(Capability::SubSessions),
        ChatAction::Send { .. }
        | ChatAction::Stop
        | ChatAction::Answer { .. }
        | ChatAction::SetMode { .. }
        | ChatAction::SetModel { .. }
        | ChatAction::Unqueue { .. } => None,
    };
    match needed {
        Some(capability) if !given.has(capability) => Err(unsupported(capability_word(capability))),
        _ => Ok(()),
    }
}

/// Whether `action` moves a card to the terminal, which only a session given the terminal may.
pub(crate) fn is_to_terminal(action: &ChatAction) -> bool {
    matches!(
        action,
        ChatAction::Answer {
            answer: CardAnswer::Terminal,
            ..
        }
    )
}

/// How `unsupported` names a capability a session was not given, as the dispatcher does.
fn capability_word(capability: Capability) -> &'static str {
    match capability {
        Capability::SlashCommands => "slashCommands",
        Capability::Effort => "setEffort",
        Capability::Retry => "retry",
        Capability::UnqueueDrop => "unqueueDrop",
        Capability::SkipQuestions => "skipQuestions",
        Capability::SubSessions => "subSession",
        _ => "capability",
    }
}

/// A message a phone sends, or starts or takes up a conversation with: a slash command that
/// opens a screen of Claude Code's in the computer's terminal is refused, since nothing but that
/// terminal could go on from it.
pub(crate) fn check_slash(text: &str) -> Result<(), ApiError> {
    match slash::route_of_text(text) {
        Some(SlashRoute::Terminal) => Err(unsupported(TERMINAL_MENU)),
        _ => Ok(()),
    }
}
