//! Whether 允許 may stand on a card: only beside all of what it allows, as on a phone's
//! notification (`remote/push/allow.rs`), measured by what a card shows. A tool that writes
//! files is allowed in the app, and so is anything where Claude runs commands without asking.

use cm_chat_proto::{CardWords, PermissionModeId};
use cm_proto::DeskNoticeOpenFor;
use cm_remote::api::mode_needs_full_access;

use super::text::{self, Fitted};
use crate::remote::push::allow::writes_files;

/// What the daemon says, by its codes, of a command that runs outside its agent's own limits: to
/// be understood before a yes, while a card shows it in one language only. A phone's notification
/// goes by the few lines that ask nothing more (`remote/push/allow.rs`), which would take 允許 off
/// every other card here that says why.
const OUTSIDE_LIMITS: &[&str] = &["agy_card_outside_sandbox", "codex_card_outside_sandbox"];

/// Why the card shows `text` but opens the app for a yes; none when the card may take it.
/// `is_whole`: nothing of it was left out before it came here.
pub(super) fn of_text(text: &str, is_whole: bool, fitted: &Fitted) -> Option<DeskNoticeOpenFor> {
    if !text::is_as_shown(text) {
        return Some(DeskNoticeOpenFor::HiddenCharacters);
    }
    let is_all = is_whole && !fitted.is_cut && text::fits(&fitted.text);
    (!is_all).then_some(DeskNoticeOpenFor::TooLong)
}

/// The same for the conversation's mode: a yes there is worth more than a glance.
pub(super) fn of_mode(mode: PermissionModeId) -> Option<DeskNoticeOpenFor> {
    match mode {
        PermissionModeId::Unknown => Some(DeskNoticeOpenFor::AppOnly),
        mode => mode_needs_full_access(mode).then_some(DeskNoticeOpenFor::FullAccess),
    }
}

pub(super) fn of_tool(tool: &str) -> Option<DeskNoticeOpenFor> {
    writes_files(tool).then_some(DeskNoticeOpenFor::WritesFiles)
}

/// The same for what the daemon says beside it.
pub(super) fn of_words(words: &[CardWords]) -> Option<DeskNoticeOpenFor> {
    let is_outside = |line: &CardWords| {
        let code = line.code.as_deref();
        code.is_some_and(|code| OUTSIDE_LIMITS.contains(&code))
    };
    words
        .iter()
        .any(is_outside)
        .then_some(DeskNoticeOpenFor::AppOnly)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn judged(command: &str) -> Option<DeskNoticeOpenFor> {
        of_text(command, true, &text::verbatim(command))
    }

    #[test]
    fn a_short_plain_command_may_be_allowed() {
        assert_eq!(judged("cargo test --locked"), None);
        assert_eq!(judged("cd app &&\n\tpnpm test"), None);
    }

    #[test]
    fn what_a_card_cannot_show_whole_opens_the_app() {
        assert_eq!(
            judged(&"echo a\n".repeat(20)),
            Some(DeskNoticeOpenFor::TooLong)
        );
        let command = "cargo test";
        assert_eq!(
            of_text(command, false, &text::verbatim(command)),
            Some(DeskNoticeOpenFor::TooLong)
        );
        for hiding in ["rm -rf a\u{a0}b", "echo \u{202e}x", "a\u{200b}b", "a\rb"] {
            assert_eq!(
                judged(hiding),
                Some(DeskNoticeOpenFor::HiddenCharacters),
                "{hiding:?}"
            );
        }
    }

    /// Nothing of these hides, yet the card leaves a part of them out.
    #[test]
    fn what_was_cleaned_out_of_a_command_opens_the_app() {
        let piled = format!("rm e{}", "\u{301}".repeat(5));
        for changed in [piled.as_str(), "\u{301}ls", "ls\n\u{301}rm x"] {
            assert_ne!(text::verbatim(changed).text, changed);
            assert_eq!(
                judged(changed),
                Some(DeskNoticeOpenFor::HiddenCharacters),
                "{changed:?}"
            );
        }
        assert_eq!(judged("rm cafe\u{301}"), None);
    }

    #[test]
    fn full_access_and_files_are_for_the_app() {
        for mode in [
            PermissionModeId::Default,
            PermissionModeId::AcceptEdits,
            PermissionModeId::Plan,
        ] {
            assert_eq!(of_mode(mode), None, "{mode:?}");
        }
        for mode in [PermissionModeId::Auto, PermissionModeId::Bypass] {
            assert_eq!(
                of_mode(mode),
                Some(DeskNoticeOpenFor::FullAccess),
                "{mode:?}"
            );
        }
        assert_eq!(
            of_mode(PermissionModeId::Unknown),
            Some(DeskNoticeOpenFor::AppOnly)
        );
        for tool in ["Write", "Edit", "MultiEdit", "NotebookEdit"] {
            assert_eq!(of_tool(tool), Some(DeskNoticeOpenFor::WritesFiles));
        }
        assert_eq!(of_tool("Bash"), None);
    }
}
