//! What a phone reads of the daemon's own errors: their category and the names in them, never
//! their sentences, which may hold a path or another detail of the computer.

use cm_proto::ErrorCode;
use cm_remote::api::{ApiError, BusyReason, Missing};

pub(crate) fn to_phone(error: &cm_proto::ApiError) -> ApiError {
    let reason = error.param("reason");
    match error.code {
        ErrorCode::NotFound => ApiError::NotFound {
            what: missing(error.param("what").unwrap_or_default()),
        },
        ErrorCode::Busy => ApiError::Busy {
            reason: match reason {
                Some("queueFull") => BusyReason::QueueFull,
                Some("inTerminal") => BusyReason::InTerminal,
                Some("inUse") => BusyReason::InUse,
                Some("expired") => BusyReason::Expired,
                _ => BusyReason::Unknown,
            },
        },
        ErrorCode::InstanceNotRunning => ApiError::AccountStopped {
            account: account_of(error),
        },
        // Another `claude` runs it: a tab on the app's own engine, or the daemon's.
        ErrorCode::ConversationInUse => ApiError::Busy {
            reason: BusyReason::InUse,
        },
        // Where it would start is no longer a folder the account may start in; which, stays here.
        ErrorCode::FolderNotShared
        | ErrorCode::FolderMissing
        | ErrorCode::FolderChanged
        | ErrorCode::FolderAccessDenied => ApiError::NotFound {
            what: Missing::Folder,
        },
        ErrorCode::InvalidRequest => match reason {
            Some(
                reason @ ("unsupported" | "slashCommand" | "desktopOnly" | "notOffered"
                | "engineOff" | "enginePaused"),
            ) => ApiError::Unsupported {
                what: reason.to_owned(),
            },
            Some("ended") => ApiError::NotFound {
                what: Missing::Conversation,
            },
            _ => ApiError::Invalid {
                field: error
                    .param("field")
                    .filter(|field| is_name(field))
                    .unwrap_or("request")
                    .to_owned(),
            },
        },
        _ => ApiError::Internal,
    }
}

fn missing(what: &str) -> Missing {
    match what {
        "account" | "instance" => Missing::Account,
        "conversation" | "chat" => Missing::Conversation,
        "item" => Missing::Item,
        "card" => Missing::Card,
        "image" => Missing::Image,
        "folder" => Missing::Folder,
        // `chat.itemText` found the item, but not its whole text as the record holds it now.
        "text" => Missing::Text,
        _ => Missing::Unknown,
    }
}

fn account_of(error: &cm_proto::ApiError) -> cm_chat_proto::InstanceId {
    error
        .param("instance")
        .and_then(|id| id.parse().ok())
        .unwrap_or_else(|| cm_chat_proto::InstanceId::from(uuid::Uuid::nil()))
}

/// A field's name, which a phone may read: short and plain.
fn is_name(text: &str) -> bool {
    (1..=32).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_category_and_drops_the_words() {
        let busy = cm_proto::ApiError::new(ErrorCode::Busy, "/Users/me/x is busy")
            .with_param("reason", "queueFull");
        assert_eq!(
            to_phone(&busy),
            ApiError::Busy {
                reason: BusyReason::QueueFull
            }
        );
        let odd = cm_proto::ApiError::invalid_request("bad").with_param("field", "/etc/passwd");
        assert_eq!(
            to_phone(&odd),
            ApiError::Invalid {
                field: "request".to_owned()
            }
        );
        let message = to_phone(&cm_proto::ApiError::internal("/secret/path")).to_remote();
        assert!(!message.message.contains("secret"));
        assert_eq!(
            to_phone(&cm_proto::ApiError::not_found("card", "?")),
            ApiError::NotFound {
                what: Missing::Card
            }
        );
    }

    /// Starting while new conversations run on the app's engine is its own refusal: a phone tells
    /// the person what to turn on at the computer, and an older one reads any refusal.
    #[test]
    fn a_start_while_the_engine_is_off_says_why() {
        use cm_remote::api::ChatStartBlock;
        for (reason, block) in [
            (
                cm_model::ChatEngineReason::Preference,
                ChatStartBlock::EngineOff,
            ),
            (cm_model::ChatEngineReason::Build, ChatStartBlock::EngineOff),
            (
                cm_model::ChatEngineReason::Server,
                ChatStartBlock::EnginePaused,
            ),
        ] {
            let error = to_phone(&crate::chat::engine_refusal(reason));
            assert_eq!(ChatStartBlock::of_error(&error), Some(block), "{reason:?}");
            assert_eq!(error.category(), cm_remote::ErrorCode::BadRequest);
        }
        assert_eq!(
            ChatStartBlock::of_error(&to_phone(&crate::chat::unsupported())),
            None,
            "the plain refusal stays apart"
        );
    }

    /// Taking a conversation up again: another `claude` running it, or a folder that went, say
    /// so without a path.
    #[test]
    fn a_conversation_in_use_or_a_folder_gone_says_so_without_its_path() {
        let elsewhere = crate::chat::claims::runs_on_app();
        assert_eq!(
            to_phone(&elsewhere),
            ApiError::Busy {
                reason: BusyReason::InUse
            }
        );
        for code in [
            ErrorCode::FolderNotShared,
            ErrorCode::FolderMissing,
            ErrorCode::FolderChanged,
            ErrorCode::FolderAccessDenied,
        ] {
            let gone = cm_proto::ApiError::new(code, "/Users/me/app is gone")
                .with_param("path", "/Users/me/app");
            let error = to_phone(&gone);
            assert_eq!(
                error,
                ApiError::NotFound {
                    what: Missing::Folder
                }
            );
            assert!(!error.to_remote().message.contains("zoe"));
        }
    }

    /// An answer to a card that waited too long and moved to the terminal is its own refusal: a
    /// phone keeps the answer and says where to give it.
    #[test]
    fn an_answer_to_a_card_that_moved_to_the_terminal_says_so() {
        let moved = cm_proto::ApiError::new(ErrorCode::Busy, "moved to /home/u terminal")
            .with_param("reason", "expired");
        assert_eq!(
            to_phone(&moved),
            ApiError::Busy {
                reason: BusyReason::Expired
            }
        );
        assert!(!to_phone(&moved).to_remote().message.contains("home"));
    }

    /// `chat.itemText` says `what: text` when the record no longer holds the item's words as it
    /// was given them: a phone tells that from an item that is not there at all.
    #[test]
    fn a_whole_text_not_readable_now_is_its_own_kind_of_missing() {
        let unreadable = cm_proto::ApiError::not_found("text", "/Users/me/.claude/x.jsonl");
        let error = to_phone(&unreadable);
        assert_eq!(
            error,
            ApiError::NotFound {
                what: Missing::Text
            }
        );
        assert!(!error.to_remote().message.contains("zoe"));
        assert_eq!(
            to_phone(&cm_proto::ApiError::not_found("item", "?")),
            ApiError::NotFound {
                what: Missing::Item
            }
        );
    }
}
