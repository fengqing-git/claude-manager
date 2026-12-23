//! What each native menu item does, and the ids that carry it through the menu system.

use cm_proto::DeskQuiet;
use serde::Serialize;

macro_rules! window_actions {
    ($($action:ident => $name:literal,)+) => {
        /// Actions the window performs itself, named like its keyboard shortcuts
        /// (`SHORTCUTS` in `src/app/shortcuts.ts`).
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(crate) enum WindowAction {
            $($action,)+
        }

        impl WindowAction {
            pub(crate) const ALL: &[WindowAction] = &[$(Self::$action,)+];

            pub(crate) fn name(self) -> &'static str {
                match self {
                    $(Self::$action => $name,)+
                }
            }
        }
    };
}

window_actions! {
    Settings => "settings",
    NewAccount => "newAccount",
    ClaudeTab => "claudeTab",
    ShellTab => "shellTab",
    ReopenTab => "reopenTab",
    ShareFolder => "shareFolder",
    CloseTab => "closeTab",
    Find => "find",
    FindNext => "findNext",
    FindPrevious => "findPrevious",
    Clear => "clear",
    Overview => "overview",
    Sidebar => "sidebar",
    FontBigger => "fontBigger",
    FontSmaller => "fontSmaller",
    FontReset => "fontReset",
    Start => "start",
    Stop => "stop",
    PreviousTab => "previousTab",
    NextTab => "nextTab",
}

/// A menu item's meaning, encoded in its id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MenuCommand {
    Window(WindowAction),
    /// The menu bar extra's account item: show that account's workspace.
    OpenAccount(u32),
    /// The menu bar extra's phone remote row: 「設定 › 手機」, on a phone asking to pair when
    /// one is.
    OpenPhoneSettings,
    /// Its row about a new phone signed in to the member: 「設定 › 手機」 as well.
    OpenPhoneNotice,
    /// Its row about phones using a conversation's terminal: 「設定 › 手機」, where their switch
    /// turns off.
    OpenPhoneTerminals,
    /// Its row of the tasks that need the person, while the Dock icon is hidden: 「協作」.
    OpenTeam,
    /// Its 「斷開」 while someone else operates this computer: over at once, without asking.
    EndSession,
    /// Its 「勿擾」: no notices from now on for so long, or notices again.
    Quiet(Option<DeskQuiet>),
    OpenApp,
    StopAll,
    CloseWindow,
    Quit,
    QuitAndStopAll,
}

const ACCOUNT_PREFIX: &str = "account:";
/// Also the action the window gets (`src/app/useMenuActions.ts`).
pub(crate) const OPEN_PHONE_SETTINGS: &str = "openPhoneSettings";
/// Also the action the window gets.
pub(crate) const OPEN_TEAM: &str = "openTeam";

impl MenuCommand {
    pub(crate) fn id(self) -> String {
        match self {
            Self::Window(action) => action.name().to_owned(),
            Self::OpenAccount(slot) => format!("{ACCOUNT_PREFIX}{slot}"),
            Self::OpenPhoneSettings => OPEN_PHONE_SETTINGS.to_owned(),
            Self::OpenPhoneNotice => "phoneNotice".to_owned(),
            Self::OpenPhoneTerminals => "phoneTerminals".to_owned(),
            Self::OpenTeam => OPEN_TEAM.to_owned(),
            Self::EndSession => "endSession".to_owned(),
            Self::Quiet(Some(DeskQuiet::Hour)) => "quietHour".to_owned(),
            Self::Quiet(Some(DeskQuiet::Morning)) => "quietMorning".to_owned(),
            Self::Quiet(None) => "quietEnd".to_owned(),
            Self::OpenApp => "openApp".to_owned(),
            Self::StopAll => "stopAll".to_owned(),
            Self::CloseWindow => "closeWindow".to_owned(),
            Self::Quit => "quit".to_owned(),
            Self::QuitAndStopAll => "quitAndStopAll".to_owned(),
        }
    }

    pub(crate) fn parse(id: &str) -> Option<Self> {
        if let Some(slot) = id.strip_prefix(ACCOUNT_PREFIX) {
            return slot.parse().ok().map(Self::OpenAccount);
        }
        let command = match id {
            OPEN_PHONE_SETTINGS => Self::OpenPhoneSettings,
            "phoneNotice" => Self::OpenPhoneNotice,
            "phoneTerminals" => Self::OpenPhoneTerminals,
            OPEN_TEAM => Self::OpenTeam,
            "endSession" => Self::EndSession,
            "quietHour" => Self::Quiet(Some(DeskQuiet::Hour)),
            "quietMorning" => Self::Quiet(Some(DeskQuiet::Morning)),
            "quietEnd" => Self::Quiet(None),
            "openApp" => Self::OpenApp,
            "stopAll" => Self::StopAll,
            "closeWindow" => Self::CloseWindow,
            "quit" => Self::Quit,
            "quitAndStopAll" => Self::QuitAndStopAll,
            _ => Self::Window(
                WindowAction::ALL
                    .iter()
                    .copied()
                    .find(|action| action.name() == id)?,
            ),
        };
        Some(command)
    }
}

/// Payload of the `cm://menu` event.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MenuRequest {
    pub(crate) action: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) slot: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip() {
        let commands = WindowAction::ALL
            .iter()
            .copied()
            .map(MenuCommand::Window)
            .chain([
                MenuCommand::OpenAccount(12),
                MenuCommand::OpenPhoneSettings,
                MenuCommand::OpenPhoneNotice,
                MenuCommand::OpenPhoneTerminals,
                MenuCommand::OpenTeam,
                MenuCommand::EndSession,
                MenuCommand::Quiet(Some(DeskQuiet::Hour)),
                MenuCommand::Quiet(Some(DeskQuiet::Morning)),
                MenuCommand::Quiet(None),
                MenuCommand::OpenApp,
                MenuCommand::StopAll,
                MenuCommand::CloseWindow,
                MenuCommand::Quit,
                MenuCommand::QuitAndStopAll,
            ]);
        for command in commands {
            assert_eq!(MenuCommand::parse(&command.id()), Some(command));
        }
        assert_eq!(MenuCommand::parse("account:x"), None);
        assert_eq!(MenuCommand::parse("explode"), None);
    }

    /// Every forwarded action must be one the window knows; see `src/app/menuActions.ts`.
    #[test]
    fn the_window_handles_every_forwarded_action() {
        let source = include_str!("../../../src/app/menuActions.ts");
        for action in WindowAction::ALL {
            assert!(
                source.contains(&format!("{}:", action.name())),
                "menuActions.ts lacks {}",
                action.name()
            );
        }
        let hook = include_str!("../../../src/app/useMenuActions.ts");
        for action in ["openAccount", OPEN_PHONE_SETTINGS, OPEN_TEAM] {
            assert!(
                hook.contains(&format!("'{action}'")),
                "useMenuActions.ts lacks {action}"
            );
        }
    }
}
