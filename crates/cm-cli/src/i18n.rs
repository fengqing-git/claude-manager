//! The command line tool's own text in each language. Error text comes from the shared
//! catalogs in cm-proto.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::sync::OnceLock;
use std::time::Duration;

use cm_client::{Client, ConnectOptions};
use cm_model::{Language, LanguagePreference};
use cm_proto::ClientKind;
use cm_proto::catalog::fill_placeholders;

/// How long help waits for a running daemon to say which language the user picked.
const PREFERENCE_TIMEOUT: Duration = Duration::from_secs(1);

const EN: &str = include_str!("../locales/en.json");
const ZH_TW: &str = include_str!("../locales/zh-TW.json");
const ZH_CN: &str = include_str!("../locales/zh-CN.json");
const JA: &str = include_str!("../locales/ja.json");

type Strings = BTreeMap<String, String>;

fn source(language: Language) -> &'static str {
    match language {
        Language::En => EN,
        Language::ZhTw => ZH_TW,
        Language::ZhCn => ZH_CN,
        Language::Ja => JA,
    }
}

fn strings(language: Language) -> &'static Strings {
    static STRINGS: [OnceLock<Strings>; Language::ALL.len()] =
        [const { OnceLock::new() }; Language::ALL.len()];
    // The embedded files are checked by tests.
    STRINGS[language as usize]
        .get_or_init(|| serde_json::from_str(source(language)).unwrap_or_default())
}

/// The language to use before the daemon has said which one the user picked.
pub(crate) fn system_language() -> Language {
    LanguagePreference::System.resolve(sys_locale::get_locale().as_deref())
}

/// The language the user picked, asked of a daemon that is already running. Never starts
/// one, so help and completions stay instant when none runs.
pub(crate) async fn preferred_language() -> Option<Language> {
    let options = ConnectOptions {
        daemon_program: None,
        ..ConnectOptions::from_env(ClientKind::Cli).ok()?
    };
    let client = tokio::time::timeout(PREFERENCE_TIMEOUT, Client::connect(&options))
        .await
        .ok()?
        .ok()?;
    Some(client.welcome().language)
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Texts {
    language: Language,
}

impl Texts {
    pub(crate) fn new(language: Language) -> Self {
        Self { language }
    }

    pub(crate) fn language(self) -> Language {
        self.language
    }

    /// The text for `key`, falling back to English and then to the key itself.
    pub(crate) fn get(self, key: &str) -> &str {
        strings(self.language)
            .get(key)
            .or_else(|| strings(Language::En).get(key))
            .map_or(key, String::as_str)
    }

    /// The text for `key` with `{name}` placeholders filled in.
    pub(crate) fn format(self, key: &str, params: &[(&str, &dyn Display)]) -> String {
        let values: BTreeMap<String, String> = params
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.to_string()))
            .collect();
        fill_placeholders(self.get(key), &values)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use cm_proto::catalog::placeholders;

    use super::*;

    fn parse(source: &str) -> Strings {
        serde_json::from_str(source).expect("locale file is valid JSON")
    }

    #[test]
    fn every_string_exists_in_every_language_with_the_same_placeholders() {
        let en = parse(EN);
        let en_keys: BTreeSet<_> = en.keys().collect();
        for &language in Language::ALL {
            let translated = parse(source(language));
            assert_eq!(en_keys, translated.keys().collect(), "{language}");
            for (key, english) in &en {
                assert_eq!(
                    placeholders(english),
                    placeholders(&translated[key]),
                    "{language} {key}"
                );
            }
        }
    }

    #[test]
    fn cjk_strings_use_full_width_punctuation() {
        for language in [Language::ZhTw, Language::ZhCn, Language::Ja] {
            for (key, text) in parse(source(language)) {
                assert!(
                    !text.contains([',', ';', '!', '?', '(', ')']),
                    "{language} {key}: {text}"
                );
            }
        }
    }

    #[test]
    fn fills_parameters() {
        let texts = Texts::new(Language::En);
        let text = texts.format("create.done", &[("name", &"Work"), ("command", &"claude1")]);
        assert!(text.contains("Work") && text.contains("claude1"), "{text}");
    }
}
