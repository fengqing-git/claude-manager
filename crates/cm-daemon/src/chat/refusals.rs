//! What the service answers when a conversation cannot do what was asked.

use cm_chat::conversation::CommandRefused;
use cm_proto::{ApiError, ErrorCode};

use super::runners::RunnerGone;

pub(crate) fn unknown_chat() -> ApiError {
    ApiError::not_found("conversation", "?")
}

pub(crate) fn ended() -> ApiError {
    ApiError::invalid_request("the conversation has ended").with_param("reason", "ended")
}

pub(crate) fn gone(_: RunnerGone) -> ApiError {
    ended()
}

/// A tab on the app's own engine runs the conversation.
pub(crate) fn in_use() -> ApiError {
    ApiError::new(ErrorCode::Busy, "the conversation runs in a tab of the app")
        .with_param("reason", "inUse")
}

/// What a refused command answers.
pub(crate) fn refused(refusal: CommandRefused) -> ApiError {
    let busy = |reason: &str| {
        ApiError::new(ErrorCode::Busy, "the conversation cannot take that now")
            .with_param("reason", reason)
    };
    match refusal {
        CommandRefused::Invalid(error) => super::handlers::invalid(&error),
        // A fork's stand-in, once the fork is named, answers so.
        CommandRefused::OtherChat => ApiError::invalid_request("the command names another chat")
            .with_param("reason", "otherChat"),
        CommandRefused::Ended => ended(),
        CommandRefused::NotReady => busy("notReady"),
        CommandRefused::Busy(reason) => busy(&super::handlers::word(&reason)),
        CommandRefused::Working => busy("working"),
        CommandRefused::Switching => busy("switching"),
        CommandRefused::NoCard => ApiError::not_found("card", "?"),
        CommandRefused::AnswerMismatch => ApiError::invalid_request("the answer does not fit"),
        CommandRefused::DesktopOnly => {
            ApiError::invalid_request("only the desktop answers this card")
                .with_param("reason", "desktopOnly")
        }
        CommandRefused::NoEntry => ApiError::not_found("queued message", "?"),
        CommandRefused::NotOffered => ApiError::invalid_request("the session does not offer that")
            .with_param("reason", "notOffered"),
        CommandRefused::NoTask => ApiError::not_found("task", "?"),
        CommandRefused::NoMenu => ApiError::not_found("terminal menu", "?"),
        CommandRefused::ModeChanged => {
            ApiError::invalid_request("the mode changed since the command was checked")
                .with_param("reason", "modeChanged")
        }
        CommandRefused::CardChanged => {
            ApiError::invalid_request("the card changed since the answer was checked")
                .with_param("reason", "cardChanged")
        }
        // Not an answer someone else gave: nobody took it, and the terminal asks now.
        CommandRefused::Expired => ApiError::new(
            ErrorCode::Busy,
            "the card waited too long and moved to the terminal",
        )
        .with_param("reason", "expired"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_to_a_card_that_moved_to_the_terminal_is_busy_with_its_own_reason() {
        let error = refused(CommandRefused::Expired);
        assert_eq!(error.code, ErrorCode::Busy);
        assert_eq!(error.param("reason"), Some("expired"));
    }

    #[test]
    fn closing_a_menu_none_holds_is_not_found_and_one_a_card_holds_is_busy() {
        let none = refused(CommandRefused::NoMenu);
        assert_eq!(none.code, ErrorCode::NotFound);
        assert_eq!(none.param("what"), Some("terminal menu"));
        let card = refused(CommandRefused::Busy(cm_proto::chat::CannotSend::InTerminal));
        assert_eq!(card.code, ErrorCode::Busy);
        assert_eq!(card.param("reason"), Some("inTerminal"));
    }
}
