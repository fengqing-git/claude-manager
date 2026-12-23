//! The keys of the menu bar's items (macOS). The page's shortcuts are defined once, by
//! `SHORTCUTS` in `src/app/shortcuts.ts`; the keys here mirror them, which a test checks. The
//! menu takes an item's keys only when the page leaves them alone. Windows has no menu bar: the
//! page answers the Windows keys listed here itself.

use super::actions::WindowAction;

/// An item's keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Keys {
    /// Keys on both platforms, written as each platform's menus write them.
    Both {
        mac: &'static str,
        windows: &'static str,
    },
    /// Keys only macOS gives the item.
    MacOnly(&'static str),
}

impl Keys {
    /// The menu item's accelerator.
    pub(super) fn accelerator(self) -> &'static str {
        match self {
            Self::Both { mac, .. } | Self::MacOnly(mac) => mac,
        }
    }
}

pub(super) fn page_keys(action: WindowAction) -> Keys {
    let page = |mac, windows| Keys::Both { mac, windows };
    match action {
        WindowAction::Settings => page("CmdOrCtrl+,", "Ctrl+,"),
        WindowAction::NewAccount => page("CmdOrCtrl+N", "Ctrl+Shift+N"),
        WindowAction::ClaudeTab => page("CmdOrCtrl+T", "Ctrl+Shift+T"),
        WindowAction::ShellTab => page("Alt+CmdOrCtrl+T", "Ctrl+Shift+`"),
        // Ctrl+Shift+T opens a new one there.
        WindowAction::ReopenTab => page("Shift+CmdOrCtrl+T", "Ctrl+Shift+U"),
        WindowAction::ShareFolder => page("Shift+CmdOrCtrl+O", "Ctrl+Shift+O"),
        WindowAction::CloseTab => page("CmdOrCtrl+W", "Ctrl+Shift+W"),
        WindowAction::Find => page("CmdOrCtrl+F", "Ctrl+Shift+F"),
        WindowAction::FindNext => page("CmdOrCtrl+G", "F3"),
        WindowAction::FindPrevious => page("Shift+CmdOrCtrl+G", "Shift+F3"),
        WindowAction::Clear => page("CmdOrCtrl+K", "Ctrl+Shift+K"),
        WindowAction::Overview => page("Alt+CmdOrCtrl+0", "Ctrl+Shift+H"),
        WindowAction::Sidebar => page("Ctrl+CmdOrCtrl+S", "Ctrl+Shift+S"),
        WindowAction::FontBigger => page("CmdOrCtrl+=", "Ctrl+="),
        WindowAction::FontSmaller => page("CmdOrCtrl+-", "Ctrl+-"),
        WindowAction::FontReset => page("CmdOrCtrl+0", "Ctrl+0"),
        WindowAction::Start => page("Alt+CmdOrCtrl+R", "Ctrl+Shift+R"),
        WindowAction::Stop => page("Alt+CmdOrCtrl+.", "Ctrl+Shift+."),
        WindowAction::PreviousTab => page("Shift+CmdOrCtrl+[", "Ctrl+Shift+Tab"),
        WindowAction::NextTab => page("Shift+CmdOrCtrl+]", "Ctrl+Tab"),
    }
}

/// Only the menu quits on macOS; on Windows the page answers to these keys.
pub(super) const QUIT: Keys = Keys::Both {
    mac: "CmdOrCtrl+Q",
    windows: "Ctrl+Shift+Q",
};
/// Ctrl+Alt+Q would be AltGr+Q, which types @ on many keyboards.
pub(super) const QUIT_AND_STOP_ALL: Keys = Keys::MacOnly("Alt+CmdOrCtrl+Q");
/// Windows closes a window with Alt+F4 itself.
pub(super) const CLOSE_WINDOW: Keys = Keys::MacOnly("Shift+CmdOrCtrl+W");

#[cfg(test)]
mod tests {
    use super::*;

    const SHORTCUTS: &str = include_str!("../../../src/app/shortcuts.ts");

    /// `Alt+CmdOrCtrl+T` as macOS shows it: `⌥⌘T`.
    fn mac_display(accelerator: &str) -> String {
        let (modifiers, key) = accelerator.rsplit_once('+').unwrap_or(("", accelerator));
        let modifiers: Vec<&str> = modifiers.split('+').collect();
        let mut display = String::new();
        for (name, symbol) in [
            ("Ctrl", '⌃'),
            ("Alt", '⌥'),
            ("Shift", '⇧'),
            ("CmdOrCtrl", '⌘'),
        ] {
            if modifiers.contains(&name) {
                display.push(symbol);
            }
        }
        display.push_str(match key {
            "=" => "+",
            "-" => "−",
            other => other,
        });
        display
    }

    fn definition(name: &str) -> &'static str {
        let start = format!("{name}: shortcut(");
        SHORTCUTS
            .lines()
            .map(str::trim)
            .find(|line| line.starts_with(&start))
            .unwrap_or_else(|| panic!("shortcuts.ts does not define {name}"))
    }

    fn assert_mirrors(name: &str, mac: &str, windows: &str) {
        let expected = format!("{name}: shortcut('{}', '{windows}')", mac_display(mac));
        assert!(
            definition(name).starts_with(&expected),
            "{name}: shortcuts.ts has `{}`, the menu `{expected}`",
            definition(name)
        );
    }

    #[test]
    fn mac_display_follows_the_menu_symbol_order() {
        assert_eq!(mac_display("Alt+CmdOrCtrl+0"), "⌥⌘0");
        assert_eq!(mac_display("Ctrl+CmdOrCtrl+S"), "⌃⌘S");
        assert_eq!(mac_display("Shift+CmdOrCtrl+["), "⇧⌘[");
        assert_eq!(mac_display("CmdOrCtrl+="), "⌘+");
        assert_eq!(mac_display("CmdOrCtrl+-"), "⌘−");
    }

    #[test]
    fn page_actions_show_the_keys_the_page_handles() {
        for action in WindowAction::ALL {
            let Keys::Both { mac, windows } = page_keys(*action) else {
                panic!("{action:?} has keys on both platforms");
            };
            assert_mirrors(action.name(), mac, windows);
        }
        let Keys::Both { mac, windows } = QUIT else {
            panic!("quitting has keys on both platforms");
        };
        assert_mirrors("quit", mac, windows);
    }

    #[test]
    fn mac_only_items_keep_their_keys() {
        assert_eq!(QUIT_AND_STOP_ALL.accelerator(), "Alt+CmdOrCtrl+Q");
        assert_eq!(CLOSE_WINDOW.accelerator(), "Shift+CmdOrCtrl+W");
        assert_eq!(
            page_keys(WindowAction::ClaudeTab).accelerator(),
            "CmdOrCtrl+T"
        );
    }
}
