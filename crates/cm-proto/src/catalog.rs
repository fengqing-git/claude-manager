//! User-facing text for errors and doctor checks in each supported language. Shared by the
//! command line tool and the app.
//!
//! The base catalogs are worded for the Mac. On Windows, the `*.windows.*` catalogs replace
//! the entries whose wording only fits the Mac; every other entry is shared.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use cm_model::Language;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::doctor::Check;
use crate::error::ApiError;

const EN: &str = include_str!("../locales/errors.en.json");
const ZH_TW: &str = include_str!("../locales/errors.zh-TW.json");
const ZH_CN: &str = include_str!("../locales/errors.zh-CN.json");
const JA: &str = include_str!("../locales/errors.ja.json");
const WINDOWS_EN: &str = include_str!("../locales/errors.windows.en.json");
const WINDOWS_ZH_TW: &str = include_str!("../locales/errors.windows.zh-TW.json");
const WINDOWS_ZH_CN: &str = include_str!("../locales/errors.windows.zh-CN.json");
const WINDOWS_JA: &str = include_str!("../locales/errors.windows.ja.json");
const CHECKS_EN: &str = include_str!("../locales/checks.en.json");
const CHECKS_ZH_TW: &str = include_str!("../locales/checks.zh-TW.json");
const CHECKS_ZH_CN: &str = include_str!("../locales/checks.zh-CN.json");
const CHECKS_JA: &str = include_str!("../locales/checks.ja.json");
const CHECKS_WINDOWS_EN: &str = include_str!("../locales/checks.windows.en.json");
const CHECKS_WINDOWS_ZH_TW: &str = include_str!("../locales/checks.windows.zh-TW.json");
const CHECKS_WINDOWS_ZH_CN: &str = include_str!("../locales/checks.windows.zh-CN.json");
const CHECKS_WINDOWS_JA: &str = include_str!("../locales/checks.windows.ja.json");

/// One language's catalogs: errors, their Windows wording, checks, and theirs.
struct Sources {
    errors: &'static str,
    windows_errors: &'static str,
    checks: &'static str,
    windows_checks: &'static str,
}

fn sources(language: Language) -> Sources {
    let (errors, windows_errors, checks, windows_checks) = match language {
        Language::En => (EN, WINDOWS_EN, CHECKS_EN, CHECKS_WINDOWS_EN),
        Language::ZhTw => (ZH_TW, WINDOWS_ZH_TW, CHECKS_ZH_TW, CHECKS_WINDOWS_ZH_TW),
        Language::ZhCn => (ZH_CN, WINDOWS_ZH_CN, CHECKS_ZH_CN, CHECKS_WINDOWS_ZH_CN),
        Language::Ja => (JA, WINDOWS_JA, CHECKS_JA, CHECKS_WINDOWS_JA),
    };
    Sources {
        errors,
        windows_errors,
        checks,
        windows_checks,
    }
}

const LANGUAGES: usize = Language::ALL.len();

/// The command line tool, the daemon, and the app describe the computer they run on.
const ON_WINDOWS: bool = cfg!(windows);

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ErrorText {
    /// What happened.
    pub title: String,
    /// How to fix it.
    pub hint: String,
}

/// One language's entries, and the Windows wording for the entries that mention the Mac.
struct Texts<T> {
    base: BTreeMap<String, T>,
    windows: BTreeMap<String, T>,
}

impl<T: DeserializeOwned> Texts<T> {
    fn parse(base: &str, windows: &str) -> Self {
        // The embedded catalogs are checked by tests; a missing text falls back to the
        // message or the key.
        Self {
            base: serde_json::from_str(base).unwrap_or_default(),
            windows: serde_json::from_str(windows).unwrap_or_default(),
        }
    }

    fn get(&self, key: &str, windows: bool) -> Option<&T> {
        let replacement = if windows { self.windows.get(key) } else { None };
        replacement.or_else(|| self.base.get(key))
    }
}

fn errors(language: Language) -> &'static Texts<ErrorText> {
    static TEXTS: [OnceLock<Texts<ErrorText>>; LANGUAGES] = [const { OnceLock::new() }; LANGUAGES];
    TEXTS[language as usize].get_or_init(|| {
        let sources = sources(language);
        Texts::parse(sources.errors, sources.windows_errors)
    })
}

fn checks(language: Language) -> &'static Texts<String> {
    static TEXTS: [OnceLock<Texts<String>>; LANGUAGES] = [const { OnceLock::new() }; LANGUAGES];
    TEXTS[language as usize].get_or_init(|| {
        let sources = sources(language);
        Texts::parse(sources.checks, sources.windows_checks)
    })
}

/// What a doctor check found, in `language`, with parameters filled in.
pub fn describe_check(check: &Check, language: Language) -> String {
    describe_check_for(check, language, ON_WINDOWS)
}

fn describe_check_for(check: &Check, language: Language, windows: bool) -> String {
    match checks(language).get(&check.key(), windows) {
        Some(text) => fill_placeholders(text, &check.params),
        None => check.key(),
    }
}

/// The title and hint for `error` in `language`, with parameters filled in.
pub fn describe(error: &ApiError, language: Language) -> ErrorText {
    describe_for(error, language, ON_WINDOWS)
}

fn describe_for(error: &ApiError, language: Language, windows: bool) -> ErrorText {
    match errors(language).get(error.code.as_str(), windows) {
        Some(text) if error.param(COMPONENT) == Some(BASE_IMAGE) => {
            let mut params = error.params.clone();
            params.insert(COMPONENT.to_owned(), base_image(language).to_owned());
            ErrorText {
                title: fill_placeholders(&hug_component(&text.title), &params),
                hint: fill_placeholders(&hug_component(&text.hint), &params),
            }
        }
        Some(text) => ErrorText {
            title: fill_placeholders(&text.title, &error.params),
            hint: fill_placeholders(&text.hint, &error.params),
        },
        None => ErrorText {
            title: error.message.clone(),
            hint: String::new(),
        },
    }
}

const COMPONENT: &str = "component";

/// The daemon names the base image this way in `{component}`, the same for every language and
/// for apps from before it was called the sandbox base image.
const BASE_IMAGE: &str = "Linux";

fn base_image(language: Language) -> &'static str {
    match language {
        Language::En => "the sandbox base image",
        Language::ZhTw => "沙箱基底映像",
        Language::ZhCn => "沙箱基础镜像",
        Language::Ja => "サンドボックスのベースイメージ",
    }
}

/// Drops the space a template keeps between `{component}` and CJK text for Latin names.
fn hug_component(template: &str) -> String {
    const SLOT: &str = "{component}";
    let Some(at) = template.find(SLOT) else {
        return template.to_owned();
    };
    let wide = |c: Option<char>| c.is_some_and(|c| !c.is_ascii());
    let (mut before, rest) = template.split_at(at);
    let mut after = &rest[SLOT.len()..];
    if let Some(trimmed) = before.strip_suffix(' ')
        && wide(trimmed.chars().next_back())
    {
        before = trimmed;
    }
    if let Some(trimmed) = after.strip_prefix(' ')
        && wide(trimmed.chars().next())
    {
        after = trimmed;
    }
    format!("{before}{SLOT}{after}")
}

/// Replaces ICU-style `{name}` placeholders with parameter values. Placeholders without a
/// value are left as they are.
pub fn fill_placeholders(template: &str, params: &BTreeMap<String, String>) -> String {
    let mut output = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        output.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('}') {
            Some(end) => {
                let name = &after[..end];
                match params.get(name) {
                    Some(value) => output.push_str(value),
                    None => output.push_str(&rest[start..start + end + 2]),
                }
                rest = &after[end + 1..];
            }
            None => {
                output.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    output.push_str(rest);
    output
}

/// The placeholder names used in a template.
pub fn placeholders(template: &str) -> BTreeSet<&str> {
    let mut names = BTreeSet::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            break;
        };
        names.insert(&after[..end]);
        rest = &after[end + 1..];
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doctor::{CheckId, CheckOutcome, CheckStatus};
    use crate::error::ErrorCode;

    type Catalog = BTreeMap<String, ErrorText>;
    type CheckCatalog = BTreeMap<String, String>;

    const HALF_WIDTH: [char; 6] = [',', ';', '!', '?', '(', ')'];

    /// The languages written with full-width punctuation.
    const CJK: [Language; 3] = [Language::ZhTw, Language::ZhCn, Language::Ja];

    fn parse(source: &str) -> Catalog {
        serde_json::from_str(source).expect("catalog is valid JSON")
    }

    fn parse_checks(source: &str) -> CheckCatalog {
        serde_json::from_str(source).expect("catalog is valid JSON")
    }

    #[test]
    fn every_code_has_text_in_every_language_with_matching_placeholders() {
        let en = parse(EN);
        for &language in Language::ALL {
            let translated = parse(sources(language).errors);
            for code in ErrorCode::ALL {
                let key = code.as_str();
                let english = en
                    .get(key)
                    .unwrap_or_else(|| panic!("{key} missing in English"));
                let text = translated
                    .get(key)
                    .unwrap_or_else(|| panic!("{key} missing in {language}"));
                assert_eq!(
                    placeholders(&english.title),
                    placeholders(&text.title),
                    "{language} {key} title"
                );
                assert_eq!(
                    placeholders(&english.hint),
                    placeholders(&text.hint),
                    "{language} {key} hint"
                );
                assert!(!text.title.is_empty() && !text.hint.is_empty(), "{key}");
            }
            assert_eq!(
                translated.len(),
                ErrorCode::ALL.len(),
                "unknown codes in {language}"
            );
        }
    }

    #[test]
    fn cjk_text_uses_full_width_punctuation() {
        for language in CJK {
            let sources = sources(language);
            for source in [sources.errors, sources.windows_errors] {
                for (key, text) in parse(source) {
                    for sentence in [&text.title, &text.hint] {
                        assert!(
                            !sentence.contains(HALF_WIDTH),
                            "{language} {key}: {sentence}"
                        );
                    }
                }
            }
            for source in [sources.checks, sources.windows_checks] {
                for (key, sentence) in parse_checks(source) {
                    assert!(
                        !sentence.contains(HALF_WIDTH),
                        "{language} {key}: {sentence}"
                    );
                }
            }
        }
    }

    #[test]
    fn describes_errors_with_their_parameters() {
        let error = ApiError::new(ErrorCode::NameTaken, "taken").with_param("name", "Work");
        let english = describe(&error, Language::En);
        assert_eq!(english.title, "The name “Work” is already in use");
        let chinese = describe(&error, Language::ZhTw);
        assert_eq!(chinese.title, "名稱「Work」已經有人使用");
        for language in [Language::ZhCn, Language::Ja] {
            let text = describe(&error, language);
            assert!(text.title.contains("Work"), "{language}: {}", text.title);
            assert_ne!(text.title, english.title, "{language}");
        }
    }

    #[test]
    fn every_check_outcome_has_text_in_every_language() {
        let en = parse_checks(CHECKS_EN);
        for &language in Language::ALL {
            let translated = parse_checks(sources(language).checks);
            let mut expected = BTreeSet::new();
            for id in CheckId::ALL {
                for outcome in id.outcomes() {
                    let key = format!("{id}.{outcome}");
                    let english = en
                        .get(&key)
                        .unwrap_or_else(|| panic!("{key} missing in English"));
                    let text = translated
                        .get(&key)
                        .unwrap_or_else(|| panic!("{key} missing in {language}"));
                    assert_eq!(
                        placeholders(english),
                        placeholders(text),
                        "{language} {key}"
                    );
                    expected.insert(key);
                }
            }
            assert_eq!(
                translated.keys().cloned().collect::<BTreeSet<_>>(),
                expected,
                "{language}"
            );
        }
    }

    #[test]
    fn describes_checks_with_their_parameters() {
        let check = Check::new(CheckId::DiskSpace, CheckStatus::Warning, CheckOutcome::Low)
            .with_param("free", 25);
        assert!(describe_check(&check, Language::En).starts_with("Only 25 GB free"));
        assert!(describe_check(&check, Language::ZhTw).contains("只剩 25 GB"));
    }

    /// Whoever holds a disk without encryption can change what is on it, not only read it.
    #[test]
    fn says_that_an_unencrypted_disk_can_be_changed_too() {
        let check = Check::new(
            CheckId::DiskLocationEncryption,
            CheckStatus::Warning,
            CheckOutcome::Off,
        );
        for (language, changes) in [
            (Language::En, "read and change"),
            (Language::ZhTw, "也能修改"),
            (Language::ZhCn, "也能修改"),
            (Language::Ja, "書き換え"),
        ] {
            let said = describe_check(&check, language);
            assert!(said.contains(changes), "{language:?}: {said}");
        }
    }

    /// Wording that only fits the Mac. Base entries that use it need Windows wording.
    const MAC_TERMS: &[&str] = &[
        "Mac",
        "macOS",
        "Apple",
        "Finder",
        "Keychain",
        "鑰匙圈",
        "VoiceOver",
        "~/Library",
        ".app",
        "Dock",
        "login shell",
        "登入 shell",
        "Virtualization.framework",
        "System Settings",
        "系統設定",
        "FileVault",
        "zsh",
        "卷宗",
        "钥匙串",
        "登录 shell",
        "系统设置",
        "宗卷",
        "キーチェーン",
        "ログインシェル",
        "システム設定",
    ];

    /// Base entries that keep their Mac wording because Windows never shows them, and why.
    const MAC_ONLY: &[(&str, &str)] = &[
        (
            "filevault.ok",
            "Windows doesn't check disk encryption: its doctor always reports filevault.unknown",
        ),
        (
            "filevault.off",
            "Windows doesn't check disk encryption: its doctor always reports filevault.unknown",
        ),
        (
            "app_move_failed",
            "only the Mac app offers moving itself to the Applications folder",
        ),
    ];

    /// Whether `text` uses `term` as a whole word, ignoring ASCII case.
    fn mentions(text: &str, term: &str) -> bool {
        let word = |c: char| c.is_ascii_alphanumeric();
        let text = text.to_ascii_lowercase();
        let term = term.to_ascii_lowercase();
        text.match_indices(&term).any(|(start, _)| {
            let end = start + term.len();
            (!term.starts_with(word) || !text[..start].ends_with(word))
                && (!term.ends_with(word) || !text[end..].starts_with(word))
        })
    }

    fn mac_terms(text: &str) -> Vec<&'static str> {
        MAC_TERMS
            .iter()
            .copied()
            .filter(|term| mentions(text, term))
            .collect()
    }

    /// Every sentence of a pair of error and check catalogs, by key.
    fn sentences(errors: &str, checks: &str) -> Vec<(String, String)> {
        let mut sentences = Vec::new();
        for (key, text) in parse(errors) {
            sentences.push((key.clone(), text.title));
            sentences.push((key, text.hint));
        }
        sentences.extend(parse_checks(checks));
        sentences
    }

    #[test]
    fn finds_mac_terms_as_whole_words() {
        assert_eq!(mac_terms("Free up space on your Mac."), ["Mac"]);
        assert_eq!(mac_terms("請清出 Mac 的磁碟空間"), ["Mac"]);
        assert_eq!(mac_terms("Open Claude Manager.app"), [".app"]);
        assert_eq!(mac_terms("your login keychain"), ["Keychain"]);
        assert!(mac_terms("machine, ~/.docker, an .appx file").is_empty());
    }

    #[test]
    fn windows_wording_replaces_base_entries_with_the_same_placeholders() {
        for &language in Language::ALL {
            let sources = sources(language);
            let base = parse(sources.errors);
            for (key, text) in parse(sources.windows_errors) {
                let shared = base
                    .get(&key)
                    .unwrap_or_else(|| panic!("{key} isn't in the {language} base catalog"));
                assert_ne!(&text, shared, "{language} {key} repeats the base text");
                assert_eq!(
                    placeholders(&text.title),
                    placeholders(&shared.title),
                    "{key} title"
                );
                assert_eq!(
                    placeholders(&text.hint),
                    placeholders(&shared.hint),
                    "{key} hint"
                );
                assert!(!text.title.is_empty() && !text.hint.is_empty(), "{key}");
            }
        }
        for &language in Language::ALL {
            let sources = sources(language);
            let base = parse_checks(sources.checks);
            for (key, text) in parse_checks(sources.windows_checks) {
                let shared = base
                    .get(&key)
                    .unwrap_or_else(|| panic!("{key} isn't in the {language} base catalog"));
                assert_ne!(&text, shared, "{language} {key} repeats the base text");
                assert_eq!(placeholders(&text), placeholders(shared), "{key}");
            }
        }
    }

    #[test]
    fn windows_wording_covers_the_same_entries_in_every_language() {
        for &language in Language::ALL {
            let sources = sources(language);
            assert_eq!(
                parse(WINDOWS_EN).into_keys().collect::<Vec<_>>(),
                parse(sources.windows_errors)
                    .into_keys()
                    .collect::<Vec<_>>(),
                "{language}"
            );
            assert_eq!(
                parse_checks(CHECKS_WINDOWS_EN)
                    .into_keys()
                    .collect::<Vec<_>>(),
                parse_checks(sources.windows_checks)
                    .into_keys()
                    .collect::<Vec<_>>(),
                "{language}"
            );
        }
    }

    #[test]
    fn mac_wording_has_windows_wording_unless_windows_never_shows_it() {
        let replaced: BTreeSet<String> = parse(WINDOWS_EN)
            .into_keys()
            .chain(parse_checks(CHECKS_WINDOWS_EN).into_keys())
            .collect();
        let mac_only: BTreeSet<&str> = MAC_ONLY.iter().map(|(key, _)| *key).collect();
        let mut mac_worded = BTreeSet::new();
        let mut missing = Vec::new();
        for (key, sentence) in Language::ALL.iter().flat_map(|&language| {
            let sources = sources(language);
            sentences(sources.errors, sources.checks)
        }) {
            let terms = mac_terms(&sentence);
            if terms.is_empty() {
                continue;
            }
            if !replaced.contains(&key) && !mac_only.contains(key.as_str()) {
                missing.push(format!("{key} ({}): {sentence}", terms.join(", ")));
            }
            mac_worded.insert(key);
        }
        assert!(
            missing.is_empty(),
            "add Windows wording, or a MAC_ONLY reason: {missing:#?}"
        );
        for key in mac_only {
            assert!(mac_worded.contains(key), "{key} has no Mac wording");
            assert!(!replaced.contains(key), "{key} has Windows wording");
        }
    }

    #[test]
    fn windows_wording_never_mentions_the_mac() {
        for (key, sentence) in Language::ALL.iter().flat_map(|&language| {
            let sources = sources(language);
            sentences(sources.windows_errors, sources.windows_checks)
        }) {
            assert!(mac_terms(&sentence).is_empty(), "{key}: {sentence}");
        }
    }

    #[test]
    fn names_the_base_image_in_each_language() {
        let missing =
            ApiError::new(ErrorCode::ComponentMissing, "no image").with_param("component", "Linux");
        let failed =
            ApiError::new(ErrorCode::DownloadFailed, "refused").with_param("component", "Linux");
        assert_eq!(
            describe(&missing, Language::ZhTw).title,
            "缺少必要的下載項目：沙箱基底映像"
        );
        assert_eq!(
            describe(&failed, Language::ZhTw).title,
            "無法下載沙箱基底映像"
        );
        assert_eq!(
            describe(&failed, Language::En).title,
            "Couldn't download the sandbox base image"
        );
        assert_eq!(
            describe(&failed, Language::Ja).title,
            "サンドボックスのベースイメージをダウンロードできませんでした"
        );
        let delivery = ApiError::new(ErrorCode::DownloadFailed, "refused")
            .with_param("component", "report.pdf");
        assert_eq!(
            describe(&delivery, Language::ZhTw).title,
            "無法下載 report.pdf"
        );
    }

    #[test]
    fn windows_shows_its_own_wording_where_there_is_one() {
        let error = ApiError::new(ErrorCode::VirtualizationUnavailable, "no hypervisor");
        assert_eq!(
            describe_for(&error, Language::En, false).title,
            "Sandboxes can't run on this Mac"
        );
        assert_eq!(
            describe_for(&error, Language::En, true).title,
            "Sandboxes can't run on this PC"
        );
        assert_eq!(
            describe_for(&error, Language::ZhTw, true).title,
            "這台電腦無法執行沙箱"
        );
        let shared = ApiError::new(ErrorCode::NameTaken, "taken").with_param("name", "Work");
        assert_eq!(
            describe_for(&shared, Language::ZhTw, true),
            describe_for(&shared, Language::ZhTw, false)
        );

        let check = Check::new(
            CheckId::Virtualization,
            CheckStatus::Error,
            CheckOutcome::Unavailable,
        );
        assert!(describe_check_for(&check, Language::En, false).starts_with("This Mac"));
        assert!(describe_check_for(&check, Language::En, true).starts_with("This PC"));
        let disk = Check::new(CheckId::DiskSpace, CheckStatus::Ok, CheckOutcome::Ok)
            .with_param("free", 80);
        assert_eq!(
            describe_check_for(&disk, Language::ZhTw, true),
            describe_check_for(&disk, Language::ZhTw, false)
        );
    }

    #[test]
    fn ssh_access_errors_read_for_each_platform_in_both_languages() {
        let conflict =
            ApiError::new(ErrorCode::SshAliasConflict, "taken").with_param("alias", "claude1");
        assert_eq!(
            describe_for(&conflict, Language::En, false).title,
            "Your SSH settings already have a host named claude1"
        );
        assert!(
            describe_for(&conflict, Language::ZhTw, false)
                .hint
                .contains("「Host claude1」")
        );
        let file = ApiError::new(ErrorCode::SshConfigNotWritable, "links outside")
            .with_param("file", "~/.ssh/config");
        for windows in [false, true] {
            assert!(
                describe_for(&file, Language::En, windows)
                    .title
                    .ends_with("in ~/.ssh/config")
            );
            assert!(
                describe_for(&file, Language::ZhTw, windows)
                    .title
                    .starts_with("無法更新 ~/.ssh/config")
            );
        }
        let missing = ApiError::new(ErrorCode::SshClientMissing, "no ssh");
        assert!(
            describe_for(&missing, Language::En, false)
                .hint
                .contains("/usr/bin/ssh")
        );
        assert!(
            describe_for(&missing, Language::ZhTw, true)
                .title
                .contains("OpenSSH")
        );
        let off = ApiError::new(ErrorCode::SshAccessDisabled, "off");
        assert_eq!(
            describe_for(&off, Language::ZhTw, true),
            describe_for(&off, Language::ZhTw, false)
        );
    }

    #[test]
    fn describes_text_for_the_platform_it_runs_on() {
        let error = ApiError::new(ErrorCode::NotEnoughDisk, "full");
        assert_eq!(
            describe(&error, Language::En),
            describe_for(&error, Language::En, cfg!(windows))
        );
    }

    #[test]
    fn fills_known_placeholders_and_keeps_unknown_ones() {
        let params = BTreeMap::from([("a".to_owned(), "1".to_owned())]);
        assert_eq!(fill_placeholders("{a} and {b}", &params), "1 and {b}");
        assert_eq!(fill_placeholders("no braces", &params), "no braces");
        assert_eq!(fill_placeholders("open { only", &params), "open { only");
        assert_eq!(placeholders("{a} {b} {a}"), BTreeSet::from(["a", "b"]));
    }
}
