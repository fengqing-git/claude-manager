//! Claude Manager's desktop shell: the window over the background service, the menu bar
//! extra, and the native pieces a web page can't reach. The daemon owns all state and logic;
//! this program only carries requests, windows, menus, and system integrations.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod accessibility;
mod browser_chrome;
mod clipboard_png;
mod commands;
mod desktop;
mod diagnostics;
mod dock;
mod editor;
mod error;
mod focus;
#[cfg(any(windows, test))]
mod foreground;
mod leaving;
mod lifecycle;
mod link;
mod linked_window;
mod logging;
mod menu;
mod native;
mod navigation;
mod nofollow;
mod notice_window;
mod on_top;
mod operated;
#[cfg(any(windows, test))]
mod page_sight;
mod paths;
mod plugin_ui;
mod selftest;
mod shell;
mod streams;
#[cfg(windows)]
mod system_menu;
#[cfg(any(target_os = "macos", test))]
mod system_notice;
#[cfg(test)]
mod test_fixtures;
mod tray;
mod update;
mod voice;
#[cfg(any(windows, test))]
mod webview_failure;
mod window;

use std::process::ExitCode;

fn main() -> ExitCode {
    shell::run()
}
