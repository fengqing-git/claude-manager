//! What the store sends is someone else's text: names, hashes and hosts are checked against
//! their patterns, and words for people are bounded and cleaned of what would hide or reorder
//! text before the app shows them.

use std::collections::BTreeMap;

use cm_model::Language;

/// An id as the store writes it: a lowercase, hyphenated UUID.
pub(crate) fn is_uuid(text: &str) -> bool {
    uuid::Uuid::parse_str(text).is_ok_and(|id| id.hyphenated().to_string() == text)
}

/// A plugin's slug: 3 to 40 lowercase letters and digits in words joined by single hyphens.
pub(crate) fn is_slug(text: &str) -> bool {
    (3..=40).contains(&text.len())
        && text.split('-').all(|word| {
            !word.is_empty()
                && word
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

/// A SHA-256 as 64 lowercase hex digits.
pub(crate) fn is_sha256(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// A host a plugin may connect to: lowercase DNS labels and a letter or punycode top level,
/// never an address.
pub(crate) fn is_host(text: &str) -> bool {
    let labels: Vec<&str> = text.split('.').collect();
    let Some((top, rest)) = labels.split_last() else {
        return false;
    };
    let is_label = |label: &str, max: usize| {
        (1..=max).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    };
    let is_top = (2..=63).contains(&top.len()) && top.bytes().all(|byte| byte.is_ascii_lowercase())
        || top
            .strip_prefix("xn--")
            .is_some_and(|tail| is_label(tail, 59));
    (1..=253).contains(&text.len())
        && !rest.is_empty()
        && rest.iter().all(|label| is_label(label, 63))
        && is_top
}

/// A path in a package as manifests write them: `/`-separated names of 1 to 64 letters, digits,
/// `_`, `-` and `.`, never starting with `.` or `-` nor ending with `.`; at most 200 bytes.
pub(crate) fn is_package_path(path: &str) -> bool {
    let is_name = |name: &str| {
        let bytes = name.as_bytes();
        let allowed =
            |byte: &u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.');
        (1..=64).contains(&bytes.len())
            && bytes.iter().all(allowed)
            && (bytes[0].is_ascii_alphanumeric() || bytes[0] == b'_')
            && bytes[bytes.len() - 1] != b'.'
    };
    (1..=200).contains(&path.len()) && path.split('/').all(is_name)
}

/// The extension of a path, lowercase: `png` for `assets/Icon.PNG`.
pub(crate) fn extension(path: &str) -> Option<String> {
    let name = path.rsplit('/').next()?;
    let (_, extension) = name.rsplit_once('.')?;
    Some(extension.to_ascii_lowercase())
}

/// A cursor the store gave: printable ASCII without spaces, at most 512 characters.
pub(crate) fn is_cursor(text: &str) -> bool {
    (1..=512).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_graphic())
}

/// Characters that hide or reorder text around them.
pub(crate) fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}'
        )
}

/// One line for people: hidden characters taken out, trimmed, at most `max` characters.
pub(crate) fn one_line(text: &str, max: usize) -> String {
    let visible: String = text.chars().filter(|c| !is_hidden(*c)).collect();
    visible
        .trim()
        .chars()
        .take(max)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

/// Text of several lines for people, such as a comment: hidden characters taken out but for
/// line breaks and tabs; `None` when it has more than `max` characters.
pub(crate) fn lines(text: &str, max: usize) -> Option<String> {
    let kept: String = text
        .chars()
        .filter(|c| matches!(c, '\n' | '\t') || !is_hidden(*c))
        .collect();
    (kept.chars().count() <= max).then_some(kept)
}

/// One line for people as the server should have sent it: `None` when it is empty or longer
/// than `max` characters once cleaned.
pub(crate) fn label(text: &str, max: usize) -> Option<String> {
    let cleaned = one_line(text, max + 1);
    (!cleaned.is_empty() && cleaned.chars().count() <= max).then_some(cleaned)
}

/// The languages whose text stands in for `language`'s, closest first: Traditional and
/// Simplified Chinese stand in for each other, then English, then any.
fn closest(language: Language) -> [Language; 4] {
    match language {
        Language::ZhTw => [Language::ZhTw, Language::ZhCn, Language::En, Language::Ja],
        Language::ZhCn => [Language::ZhCn, Language::ZhTw, Language::En, Language::Ja],
        Language::Ja => [Language::Ja, Language::En, Language::ZhTw, Language::ZhCn],
        Language::En => [Language::En, Language::ZhTw, Language::ZhCn, Language::Ja],
    }
}

/// How many of `closest(language)` are `language` itself in another script.
fn same_language(language: Language) -> usize {
    match language {
        Language::ZhTw | Language::ZhCn => 2,
        Language::En | Language::Ja => 1,
    }
}

fn written(texts: &BTreeMap<String, String>, language: Language) -> Option<(Language, &str)> {
    texts
        .get(language.as_str())
        .filter(|text| !text.trim().is_empty())
        .map(|text| (language, text.as_str()))
}

/// The text in `language`, else the closest one the writer used: Traditional and Simplified
/// Chinese stand in for each other, then English, then any.
pub(crate) fn pick(
    texts: &BTreeMap<String, String>,
    language: Language,
) -> Option<(Language, &str)> {
    closest(language)
        .into_iter()
        .find_map(|language| written(texts, language))
}

/// A plugin's name for people reading `language`: its `names` in that language or the same
/// language in the other script, else its `name`, which the publisher wrote for everyone else.
pub(crate) fn plugin_name<'a>(
    names: &'a BTreeMap<String, String>,
    name: &'a str,
    language: Language,
) -> &'a str {
    closest(language)
        .into_iter()
        .take(same_language(language))
        .find_map(|language| written(names, language))
        .map_or(name, |(_, text)| text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_the_stores_patterns() {
        assert!(is_uuid("5f0c8a52-7c1e-4b0e-9a56-2d4c1f7b9e10"));
        assert!(!is_uuid("5F0C8A52-7C1E-4B0E-9A56-2D4C1F7B9E10"));
        assert!(!is_uuid("5f0c8a527c1e4b0e9a562d4c1f7b9e10"));
        for slug in ["weather-helper", "abc", "a1-b2-c3"] {
            assert!(is_slug(slug), "{slug}");
        }
        for slug in [
            "ab",
            "-abc",
            "abc-",
            "a--b",
            "Abc",
            "a_b",
            &"a".repeat(41),
            "../x",
        ] {
            assert!(!is_slug(slug), "{slug}");
        }
        assert!(is_sha256(&"ab".repeat(32)));
        assert!(!is_sha256(&"AB".repeat(32)));
        assert!(!is_sha256(&"ab".repeat(31)));
        for host in [
            "api.open-meteo.com",
            "a.io",
            "xn--fiq228c.xn--fiqs8s",
            "x1.example.org",
        ] {
            assert!(is_host(host), "{host}");
        }
        for host in [
            "localhost",
            "127.0.0.1",
            "Example.com",
            "-a.com",
            "a-.com",
            "a..com",
            ".a.com",
            "a.c",
            "*.example.com",
            "example.com.",
            "a.com:80",
        ] {
            assert!(!is_host(host), "{host}");
        }
    }

    #[test]
    fn package_paths_are_plain() {
        for path in [
            "assets/icon.png",
            "ui/index.html",
            "a",
            "_x/b-c.d",
            "bin/x86_64-pc-windows-msvc/p.exe",
        ] {
            assert!(is_package_path(path), "{path}");
        }
        let long = "a".repeat(65);
        for path in [
            "", "/a", "a/", "a//b", "./a", "../a", "a/..", ".hidden", "a.", "-a", "a b", "a\\b",
            "é", &long,
        ] {
            assert!(!is_package_path(path), "{path}");
        }
        assert_eq!(extension("assets/Icon.SVG").as_deref(), Some("svg"));
        assert_eq!(extension("assets.d/icon"), None);
        assert!(is_cursor("WzEyOCwiNWYwYyJd"));
        assert!(!is_cursor("a b"));
        assert!(!is_cursor(""));
    }

    #[test]
    fn text_for_people_is_cleaned_and_bounded() {
        assert_eq!(one_line("  Sky\u{202e} Studio\n ", 40), "Sky Studio");
        assert_eq!(one_line("天氣小幫手天氣", 5), "天氣小幫手");
        assert_eq!(lines("a\nb\u{200b}\tc", 10).as_deref(), Some("a\nb\tc"));
        assert_eq!(lines(&"字".repeat(11), 10), None);
        assert_eq!(label(" ", 10), None);
        assert_eq!(label(&"x".repeat(11), 10), None);
        assert_eq!(label("Sky Studio", 10).as_deref(), Some("Sky Studio"));
    }

    #[test]
    fn picks_the_closest_language() {
        let texts: BTreeMap<String, String> = [("zh-CN", "简体"), ("en", "English"), ("ja", "")]
            .into_iter()
            .map(|(language, text)| (language.to_owned(), text.to_owned()))
            .collect();
        assert_eq!(pick(&texts, Language::ZhTw), Some((Language::ZhCn, "简体")));
        assert_eq!(pick(&texts, Language::Ja), Some((Language::En, "English")));
        assert_eq!(pick(&texts, Language::En), Some((Language::En, "English")));
        assert_eq!(pick(&BTreeMap::new(), Language::En), None);
    }

    #[test]
    fn a_plugin_is_named_in_the_language_or_its_other_script_else_by_its_name() {
        let names = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
            pairs
                .iter()
                .map(|(language, text)| ((*language).to_owned(), (*text).to_owned()))
                .collect()
        };
        let all = names(&[
            ("zh-TW", "帳號動態"),
            ("zh-CN", "账号动态"),
            ("en", "Account activity"),
            ("ja", "アカウントの動き"),
        ]);
        for (language, expected) in [
            (Language::ZhTw, "帳號動態"),
            (Language::ZhCn, "账号动态"),
            (Language::En, "Account activity"),
            (Language::Ja, "アカウントの動き"),
        ] {
            assert_eq!(plugin_name(&all, "Activity", language), expected);
        }
        let traditional = names(&[("zh-TW", "帳號動態"), ("en", " ")]);
        assert_eq!(
            plugin_name(&traditional, "Activity", Language::ZhCn),
            "帳號動態"
        );
        assert_eq!(
            plugin_name(&traditional, "Activity", Language::En),
            "Activity"
        );
        assert_eq!(
            plugin_name(&traditional, "Activity", Language::Ja),
            "Activity"
        );
        assert_eq!(
            plugin_name(&BTreeMap::new(), "Activity", Language::ZhTw),
            "Activity"
        );
    }
}
