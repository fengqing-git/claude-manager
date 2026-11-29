//! `account.options`: what a new conversation of an account may start with, before any of its
//! conversations has been opened. The daemon does not read an account's models or its default
//! mode yet, so it offers the CLI's modes and no model list. Which of them a phone may choose,
//! and which are dangerous, `cm_remote`'s dispatcher marks for each phone.

use cm_chat_proto::PermissionModeId;
use cm_remote::api::{AccountOptions, ModeChoice};

/// The permission modes every account's CLI has, in the order to show them.
pub(crate) fn cli_modes() -> AccountOptions {
    let modes = [
        (PermissionModeId::Default, "Ask before edits"),
        (PermissionModeId::AcceptEdits, "Accept edits"),
        (PermissionModeId::Plan, "Plan"),
        (PermissionModeId::Auto, "Auto"),
        (PermissionModeId::Bypass, "Full access"),
    ];
    AccountOptions {
        models: Vec::new(),
        model: None,
        modes: modes
            .into_iter()
            .map(|(id, label)| ModeChoice::new(id, label))
            .collect(),
        mode: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cli_modes_say_which_let_claude_run_commands_without_asking() {
        let marked: Vec<(PermissionModeId, bool)> = cli_modes()
            .modes
            .iter()
            .map(|mode| (mode.id, mode.is_dangerous))
            .collect();
        assert_eq!(
            marked,
            vec![
                (PermissionModeId::Default, false),
                (PermissionModeId::AcceptEdits, false),
                (PermissionModeId::Plan, false),
                (PermissionModeId::Auto, true),
                (PermissionModeId::Bypass, true),
            ]
        );
        assert!(cli_modes().modes.iter().all(|mode| !mode.is_allowed));
    }
}
