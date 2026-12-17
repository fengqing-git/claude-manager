//! `cm config`: preferences under short, stable key names.

use std::str::FromStr;

use cm_model::{Appearance, LanguagePreference, Preferences, QuitBehavior};
use cm_proto::method;
use cm_proto::{PreferencesPatch, ResourcesPatch, TerminalPatch};

use crate::app::{App, Failure};
use crate::cli::ConfigCommand;
use crate::i18n::Texts;
use crate::output::print_json;
use crate::units::{format_mebibytes, parse_gibibytes, parse_mebibytes};

const KEYS: &[&str] = &[
    "language",
    "appearance",
    "idle-stop-minutes",
    "quit-behavior",
    "menu-bar",
    "hide-dock-icon",
    "terminal.font-size",
    "terminal.theme",
    "terminal.screen-reader",
    "default.cpus",
    "default.memory",
    "default.disk",
    "share-with-mac",
    "copy-from-linux",
    "onboarding-done",
];

pub(crate) async fn run(app: &mut App, command: ConfigCommand) -> Result<i32, Failure> {
    match command {
        ConfigCommand::List { json } => {
            let preferences = app.call::<method::PrefsGet>(()).await?;
            if json {
                print_json(&preferences)?;
                return Ok(0);
            }
            for key in KEYS {
                println!(
                    "{key} = {}",
                    value_of(&preferences, key).unwrap_or_default()
                );
            }
            Ok(0)
        }
        ConfigCommand::Get { key } => {
            let preferences = app.call::<method::PrefsGet>(()).await?;
            let value =
                value_of(&preferences, &key).ok_or_else(|| unknown_key(app.texts(), &key))?;
            println!("{value}");
            Ok(0)
        }
        ConfigCommand::Set { key, value } => {
            if !KEYS.contains(&key.as_str()) {
                return Err(unknown_key(app.texts(), &key));
            }
            if !works_here(&key) {
                return Err(Failure::Message(
                    app.texts().format("config.mac_only", &[("key", &key)]),
                ));
            }
            let patch = patch_for(&key, &value).ok_or_else(|| {
                Failure::Message(
                    app.texts()
                        .format("config.invalid_value", &[("key", &key), ("value", &value)]),
                )
            })?;
            let preferences = app.call::<method::PrefsUpdate>(patch).await?;
            for key in std::iter::once(key.as_str()).chain(linked_key(&key)) {
                println!(
                    "{key} = {}",
                    value_of(&preferences, key).unwrap_or_default()
                );
            }
            Ok(0)
        }
    }
}

/// Only the Mac has a Dock icon to hide; Windows drops the taskbar button with the window.
fn works_here(key: &str) -> bool {
    key != "hide-dock-icon" || cfg!(target_os = "macos")
}

/// The daemon keeps the menu bar extra on while the Dock icon is hidden (the way back to a
/// closed window), so setting one can change the other; both are shown.
fn linked_key(key: &str) -> Option<&'static str> {
    match key {
        "hide-dock-icon" => Some("menu-bar"),
        "menu-bar" if cfg!(target_os = "macos") => Some("hide-dock-icon"),
        _ => None,
    }
}

fn unknown_key(texts: Texts, key: &str) -> Failure {
    Failure::Message(texts.format("config.unknown_key", &[("key", &key)]))
}

fn value_of(preferences: &Preferences, key: &str) -> Option<String> {
    Some(match key {
        "language" => preferences.language.to_string(),
        "appearance" => preferences.appearance.to_string(),
        "idle-stop-minutes" => preferences.idle_stop_minutes.to_string(),
        "quit-behavior" => preferences.quit_behavior.to_string(),
        "menu-bar" => preferences.menu_bar.to_string(),
        "hide-dock-icon" => preferences.hide_icon_in_background.to_string(),
        "terminal.font-size" => preferences.terminal.font_size.to_string(),
        "terminal.theme" => preferences.terminal.theme.clone(),
        "terminal.screen-reader" => preferences.terminal.screen_reader.to_string(),
        "default.cpus" => preferences.default_resources.cpus.to_string(),
        "default.memory" => format_mebibytes(preferences.default_resources.memory_mib),
        "default.disk" => format!("{} GB", preferences.default_resources.disk_gib),
        "share-with-mac" => preferences.share_with_mac.to_string(),
        "copy-from-linux" => preferences.copy_from_linux.to_string(),
        "onboarding-done" => preferences.onboarding_done.to_string(),
        _ => return None,
    })
}

/// The change for `key`, or `None` when `value` does not fit it. Ranges are checked by the
/// daemon.
fn patch_for(key: &str, value: &str) -> Option<PreferencesPatch> {
    let mut patch = PreferencesPatch::default();
    match key {
        "language" => patch.language = Some(LanguagePreference::from_str(value).ok()?),
        "appearance" => patch.appearance = Some(Appearance::from_str(value).ok()?),
        "idle-stop-minutes" => patch.idle_stop_minutes = Some(value.parse().ok()?),
        "quit-behavior" => patch.quit_behavior = Some(QuitBehavior::from_str(value).ok()?),
        "menu-bar" => patch.menu_bar = Some(parse_bool(value)?),
        "hide-dock-icon" => patch.hide_icon_in_background = Some(parse_bool(value)?),
        "terminal.font-size" => {
            patch.terminal = TerminalPatch {
                font_size: Some(value.parse().ok()?),
                ..TerminalPatch::default()
            };
        }
        "terminal.theme" => {
            patch.terminal = TerminalPatch {
                theme: Some(value.to_owned()),
                ..TerminalPatch::default()
            };
        }
        "terminal.screen-reader" => {
            patch.terminal = TerminalPatch {
                screen_reader: Some(parse_bool(value)?),
                ..TerminalPatch::default()
            };
        }
        "default.cpus" => {
            patch.default_resources = ResourcesPatch {
                cpus: Some(value.parse().ok()?),
                ..ResourcesPatch::default()
            };
        }
        "default.memory" => {
            patch.default_resources = ResourcesPatch {
                memory_mib: Some(parse_mebibytes(value)?),
                ..ResourcesPatch::default()
            };
        }
        "default.disk" => {
            patch.default_resources = ResourcesPatch {
                disk_gib: Some(parse_gibibytes(value)?),
                ..ResourcesPatch::default()
            };
        }
        "share-with-mac" => patch.share_with_mac = Some(parse_bool(value)?),
        "copy-from-linux" => patch.copy_from_linux = Some(parse_bool(value)?),
        "onboarding-done" => patch.onboarding_done = Some(parse_bool(value)?),
        _ => return None,
    }
    Some(patch)
}

fn parse_bool(value: &str) -> Option<bool> {
    match value.to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" | "1" => Some(true),
        "false" | "no" | "off" | "0" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_can_be_read_and_written() {
        let preferences = Preferences::default();
        for key in KEYS {
            assert!(value_of(&preferences, key).is_some(), "{key}");
        }
        assert_eq!(
            patch_for("language", "zh-TW").unwrap().language,
            Some(LanguagePreference::ZhTw)
        );
        assert_eq!(
            patch_for("default.memory", "8G")
                .unwrap()
                .default_resources
                .memory_mib,
            Some(8192)
        );
        assert_eq!(patch_for("menu-bar", "off").unwrap().menu_bar, Some(false));
        assert_eq!(
            patch_for("hide-dock-icon", "on")
                .unwrap()
                .hide_icon_in_background,
            Some(true)
        );
        assert_eq!(
            patch_for("copy-from-linux", "off").unwrap().copy_from_linux,
            Some(false)
        );
        assert_eq!(
            value_of(&preferences, "copy-from-linux").as_deref(),
            Some("true")
        );
        assert!(patch_for("menu-bar", "maybe").is_none());
        assert!(patch_for("nonsense", "1").is_none());
    }

    #[test]
    fn hides_the_dock_icon_only_on_a_mac_and_shows_the_menu_bar_extra_with_it() {
        assert_eq!(works_here("hide-dock-icon"), cfg!(target_os = "macos"));
        assert!(works_here("menu-bar"));
        assert_eq!(linked_key("hide-dock-icon"), Some("menu-bar"));
        assert_eq!(
            linked_key("menu-bar"),
            cfg!(target_os = "macos").then_some("hide-dock-icon")
        );
        assert_eq!(linked_key("language"), None);
    }
}
