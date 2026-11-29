use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::instance::Resources;
use crate::shortcut::ShortcutPreferences;
use crate::validation::{ParseEnumError, ValidationError};

const MAX_IDLE_STOP_MINUTES: u32 = 24 * 60;
const FONT_SIZES: std::ops::RangeInclusive<u32> = 8..=32;
const MAX_THEME_LEN: usize = 40;

/// App-wide settings chosen by the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct Preferences {
    pub language: LanguagePreference,
    pub appearance: Appearance,
    /// Minutes without sessions before a running account stops; 0 means never.
    pub idle_stop_minutes: u32,
    pub quit_behavior: QuitBehavior,
    pub menu_bar: bool,
    /// macOS: while the main window is closed, Claude Manager leaves the Dock and only its
    /// menu bar extra stays (`docs/desktop.md`). Windows hides the taskbar button with the
    /// window anyway.
    pub hide_icon_in_background: bool,
    pub terminal: TerminalPreferences,
    pub default_resources: Resources,
    /// Retired with the account conversation pool; kept so older versions read it back.
    pub share_with_mac: bool,
    /// Conversation sync for every account whose own switch is on (`docs/conversation-sync.md`).
    pub conversation_sync: bool,
    /// Every account existing before conversation sync was switched on once; never again.
    pub conversation_sync_upgraded: bool,
    /// The person was told that conversations now follow them between accounts.
    pub conversation_sync_introduced: bool,
    /// Puts what programs in Linux copy (OSC 52) on this computer's clipboard, right after
    /// the person's own input. Off: those sequences reach the terminal unchanged.
    pub copy_from_linux: bool,
    pub onboarding_done: bool,
    /// Where the terminal commands are installed; changed only through `shortcuts.*`.
    pub shortcuts: Option<ShortcutPreferences>,
    pub wallpaper: WallpaperPreferences,
    /// Phone remote control (`docs/daemon-chat/remote.md`); changed only through
    /// `remote.setEnabled`, and signing out leaves it as it is.
    pub phone_remote: bool,
    /// Which engine runs the chat tabs that start from now on (`docs/daemon-chat/stage2.md`,
    /// 遷移與回退); left out while it is `auto`.
    #[serde(skip_serializing_if = "ChatEnginePreference::is_auto")]
    #[cfg_attr(feature = "ts", ts(as = "Option<ChatEnginePreference>", optional))]
    pub chat_engine: ChatEnginePreference,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            language: LanguagePreference::System,
            appearance: Appearance::System,
            idle_stop_minutes: 30,
            quit_behavior: QuitBehavior::Ask,
            menu_bar: true,
            hide_icon_in_background: false,
            terminal: TerminalPreferences::default(),
            default_resources: Resources::DEFAULT,
            share_with_mac: false,
            conversation_sync: true,
            conversation_sync_upgraded: false,
            conversation_sync_introduced: false,
            copy_from_linux: true,
            onboarding_done: false,
            shortcuts: None,
            wallpaper: WallpaperPreferences::default(),
            phone_remote: false,
            chat_engine: ChatEnginePreference::Auto,
        }
    }
}

impl Preferences {
    pub fn validate(&self) -> Result<(), ValidationError> {
        if self.idle_stop_minutes > MAX_IDLE_STOP_MINUTES {
            return Err(ValidationError::Preference("idleStopMinutes"));
        }
        if !FONT_SIZES.contains(&self.terminal.font_size) {
            return Err(ValidationError::Preference("terminal.fontSize"));
        }
        let theme = &self.terminal.theme;
        let is_theme_valid = (1..=MAX_THEME_LEN).contains(&theme.len())
            && theme
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !is_theme_valid {
            return Err(ValidationError::Preference("terminal.theme"));
        }
        if let Some(shortcuts) = &self.shortcuts {
            shortcuts.validate()?;
        }
        self.wallpaper.validate()?;
        self.default_resources.validate()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct TerminalPreferences {
    pub font_size: u32,
    pub theme: String,
    pub screen_reader: bool,
}

impl Default for TerminalPreferences {
    fn default() -> Self {
        Self {
            font_size: 12,
            theme: "system".to_owned(),
            screen_reader: false,
        }
    }
}

macro_rules! string_enum {
    ($(#[$meta:meta])* $name:ident($kind:literal) { $($variant:ident => $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
        pub enum $name {
            $(#[serde(rename = $text)] $variant),+
        }

        impl $name {
            pub const ALL: &[Self] = &[$(Self::$variant),+];

            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text),+
                }
            }
        }

        impl FromStr for $name {
            type Err = ParseEnumError;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                Self::ALL
                    .iter()
                    .copied()
                    .find(|value| value.as_str().eq_ignore_ascii_case(text))
                    .ok_or_else(|| ParseEnumError { kind: $kind, value: text.to_owned() })
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

mod chat_engine;
mod wallpaper;

pub use chat_engine::{
    ChatEngine, ChatEngineChoice, ChatEnginePreference, ChatEngineReason, DEVELOPMENT_CHAT_ENGINE,
    RELEASE_CHAT_ENGINE, build_default as chat_engine_build_default,
};
pub use wallpaper::{WallpaperFit, WallpaperPreferences};

string_enum!(
    /// Interface language as chosen by the user.
    LanguagePreference("language") {
        System => "system",
        En => "en",
        ZhTw => "zh-TW",
        ZhCn => "zh-CN",
        Ja => "ja",
    }
);

string_enum!(
    /// A language the interface is available in.
    Language("language") {
        En => "en",
        ZhTw => "zh-TW",
        ZhCn => "zh-CN",
        Ja => "ja",
    }
);

string_enum!(
    Appearance("appearance") {
        System => "system",
        Light => "light",
        Dark => "dark",
    }
);

string_enum!(
    /// What quitting the app does to running accounts.
    QuitBehavior("quit behavior") {
        Ask => "ask",
        Keep => "keep",
        Stop => "stop",
    }
);

impl LanguagePreference {
    /// Picks the interface language, falling back to the system locale (such as `zh-Hant-TW`
    /// on the Mac or `zh-CN` on Windows).
    pub fn resolve(self, system_locale: Option<&str>) -> Language {
        match self {
            Self::En => Language::En,
            Self::ZhTw => Language::ZhTw,
            Self::ZhCn => Language::ZhCn,
            Self::Ja => Language::Ja,
            Self::System => system_locale.map_or(Language::En, Language::from_locale),
        }
    }
}

impl Language {
    /// The interface language for a locale such as `zh-Hans-CN`, `zh_TW.UTF-8`, or `ja-JP`.
    /// A script decides Chinese before a region; Chinese with neither reads Traditional.
    pub fn from_locale(locale: &str) -> Self {
        let locale = locale.to_ascii_lowercase().replace('_', "-");
        let mut parts = locale.split(['-', '.', '@']);
        match parts.next() {
            Some("zh") => {
                let rest: Vec<&str> = parts.collect();
                if rest.contains(&"hans") {
                    Self::ZhCn
                } else if rest.contains(&"hant") {
                    Self::ZhTw
                } else if rest.iter().any(|part| matches!(*part, "cn" | "sg" | "my")) {
                    Self::ZhCn
                } else {
                    Self::ZhTw
                }
            }
            Some("ja") => Self::Ja,
            _ => Self::En,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_product_decisions() {
        let preferences = Preferences::default();
        assert_eq!(preferences.idle_stop_minutes, 30);
        assert_eq!(preferences.terminal.font_size, 12);
        assert!(!preferences.share_with_mac);
        assert!(preferences.copy_from_linux);
        assert!(preferences.validate().is_ok());
    }

    #[test]
    fn missing_fields_take_defaults() {
        let preferences: Preferences =
            serde_json::from_str(r#"{"language":"zh-TW","terminal":{"fontSize":15}}"#).unwrap();
        assert_eq!(preferences.language, LanguagePreference::ZhTw);
        assert_eq!(preferences.terminal.font_size, 15);
        assert_eq!(preferences.terminal.theme, "system");
        assert_eq!(preferences.quit_behavior, QuitBehavior::Ask);
        // Saved before the setting existed: copying is on.
        assert!(preferences.copy_from_linux);
        assert!(!preferences.phone_remote);
        assert!(!preferences.hide_icon_in_background);
        assert_eq!(preferences.chat_engine, ChatEnginePreference::Auto);
    }

    #[test]
    fn keeps_the_app_icon_in_the_background_until_told_otherwise() {
        let wire = serde_json::to_value(Preferences::default()).unwrap();
        assert_eq!(wire["hideIconInBackground"], serde_json::Value::Bool(false));
        let hidden: Preferences = serde_json::from_str(r#"{"hideIconInBackground":true}"#).unwrap();
        assert!(hidden.hide_icon_in_background);
        assert!(
            hidden.menu_bar,
            "the menu bar extra is a preference of its own"
        );
    }

    #[test]
    fn phone_remote_is_off_until_turned_on() {
        let preferences = Preferences::default();
        assert!(!preferences.phone_remote);
        let wire = serde_json::to_value(&preferences).unwrap();
        assert_eq!(wire["phoneRemote"], serde_json::Value::Bool(false));
        let on: Preferences = serde_json::from_str(r#"{"phoneRemote":true}"#).unwrap();
        assert!(on.phone_remote);
        assert!(on.validate().is_ok());
    }

    #[test]
    fn keeps_the_chat_engine_out_of_the_saved_form_while_it_is_auto() {
        let wire = serde_json::to_value(Preferences::default()).unwrap();
        assert!(wire.get("chatEngine").is_none(), "{wire}");
        let chosen = Preferences {
            chat_engine: ChatEnginePreference::Daemon,
            ..Preferences::default()
        };
        let wire = serde_json::to_value(&chosen).unwrap();
        assert_eq!(wire["chatEngine"], "daemon");
        assert_eq!(serde_json::from_value::<Preferences>(wire).unwrap(), chosen);
    }

    #[test]
    fn rejects_out_of_range_values() {
        let with_terminal = |terminal| Preferences {
            terminal,
            ..Preferences::default()
        };
        let large_font = TerminalPreferences {
            font_size: 99,
            ..TerminalPreferences::default()
        };
        assert!(with_terminal(large_font).validate().is_err());
        let bad_theme = TerminalPreferences {
            theme: "Bad Theme".into(),
            ..TerminalPreferences::default()
        };
        assert!(with_terminal(bad_theme).validate().is_err());
        let long_idle = Preferences {
            idle_stop_minutes: 100_000,
            ..Preferences::default()
        };
        assert!(long_idle.validate().is_err());
    }

    #[test]
    fn system_language_follows_the_mac_locale() {
        let system = LanguagePreference::System;
        assert_eq!(system.resolve(Some("zh-Hant-TW")), Language::ZhTw);
        assert_eq!(system.resolve(Some("en-US")), Language::En);
        assert_eq!(system.resolve(None), Language::En);
        assert_eq!(LanguagePreference::En.resolve(Some("zh-TW")), Language::En);
        assert_eq!(
            "zh-tw".parse::<LanguagePreference>().unwrap(),
            LanguagePreference::ZhTw
        );
        assert_eq!(serde_json::to_string(&Language::ZhTw).unwrap(), "\"zh-TW\"");
    }

    #[test]
    fn system_language_tells_chinese_scripts_and_regions_apart() {
        let cases = [
            ("zh-Hans-CN", Language::ZhCn),
            ("zh-Hans", Language::ZhCn),
            ("zh-CN", Language::ZhCn),
            ("zh-SG", Language::ZhCn),
            ("zh_CN.UTF-8", Language::ZhCn),
            ("zh-Hans-TW", Language::ZhCn),
            ("zh-Hant-TW", Language::ZhTw),
            ("zh-Hant", Language::ZhTw),
            ("zh-TW", Language::ZhTw),
            ("zh-HK", Language::ZhTw),
            ("zh-Hant-HK", Language::ZhTw),
            ("zh", Language::ZhTw),
            ("ja-JP", Language::Ja),
            ("ja", Language::Ja),
            ("en-GB", Language::En),
            ("fr-FR", Language::En),
            ("jav", Language::En),
        ];
        for (locale, expected) in cases {
            assert_eq!(
                LanguagePreference::System.resolve(Some(locale)),
                expected,
                "{locale}"
            );
        }
        assert_eq!(LanguagePreference::Ja.resolve(Some("zh-TW")), Language::Ja);
        assert_eq!(
            "zh-cn".parse::<LanguagePreference>().unwrap(),
            LanguagePreference::ZhCn
        );
        assert_eq!(serde_json::to_string(&Language::ZhCn).unwrap(), "\"zh-CN\"");
        assert_eq!(serde_json::to_string(&Language::Ja).unwrap(), "\"ja\"");
    }
}
