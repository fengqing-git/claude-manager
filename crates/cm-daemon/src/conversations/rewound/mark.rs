//! The mark on the title of a conversation from before a rewind, worded as the desktop words it
//! (`chat.rewind.originalTitle`). It comes first and the title loses its end, both here and where
//! a list has no room for it.

use std::collections::HashSet;

use cm_model::Language;
use cm_proto::MAX_CONVERSATION_TITLE;
use cm_proto::chat::limits::cut_chars;

/// The mark's words before its number and after it.
fn words(language: Language) -> (&'static str, &'static str) {
    match language {
        Language::En => ("(Before rewind", ") "),
        Language::ZhTw => ("（倒回前", "）"),
        Language::ZhCn => ("（回退前", "）"),
        Language::Ja => ("（巻き戻し前", "）"),
    }
}

/// The first of a name goes without its number.
fn mark_of(number: usize, language: Language) -> String {
    let (before, after) = words(language);
    if number == 1 {
        format!("{before}{after}")
    } else {
        format!("{before} {number}{after}")
    }
}

/// The title as it was before a rewind marked it: the app may have been in any language then.
pub(super) fn unmarked(title: &str) -> &str {
    Language::ALL
        .iter()
        .find_map(|language| without_mark(title, *language))
        .unwrap_or(title)
}

fn without_mark(title: &str, language: Language) -> Option<&str> {
    let (before, after) = words(language);
    let rest = title.strip_prefix(before)?;
    let numbered = rest.strip_prefix(' ').and_then(|number| {
        let end = number.trim_start_matches(|digit: char| digit.is_ascii_digit());
        (end.len() < number.len()).then_some(end)
    });
    numbered.unwrap_or(rest).strip_prefix(after)
}

/// Every run of control characters, which no title is kept with, as one space.
fn one_line(title: &str) -> String {
    let parts: Vec<&str> = title
        .split(char::is_control)
        .filter(|part| !part.is_empty())
        .collect();
    parts.join(" ").trim().to_owned()
}

fn shortened(title: &str, room: usize) -> String {
    if title.chars().count() <= room {
        return title.to_owned();
    }
    format!("{}…", cut_chars(title, room.saturating_sub(1)))
}

/// `title` marked once, and numbered where that name is `taken`.
pub(super) fn marked(title: &str, language: Language, taken: &HashSet<&str>) -> String {
    let title = one_line(title);
    let plain = unmarked(&title);
    let mut number = 1;
    loop {
        let mark = mark_of(number, language);
        let room = MAX_CONVERSATION_TITLE.saturating_sub(mark.chars().count());
        let named = mark + &shortened(plain, room);
        if !taken.contains(named.as_str()) {
            return named;
        }
        number += 1;
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    const NONE_TAKEN: &[&str] = &[];

    fn marked_beside(title: &str, language: Language, taken: &[&str]) -> String {
        let taken: HashSet<&str> = taken.iter().copied().collect();
        marked(title, language, &taken)
    }

    #[test]
    fn the_mark_comes_before_the_title_in_the_apps_language() {
        for (language, first, second) in [
            (Language::ZhTw, "（倒回前）首頁", "（倒回前 2）首頁"),
            (Language::ZhCn, "（回退前）首頁", "（回退前 2）首頁"),
            (
                Language::En,
                "(Before rewind) 首頁",
                "(Before rewind 2) 首頁",
            ),
            (Language::Ja, "（巻き戻し前）首頁", "（巻き戻し前 2）首頁"),
        ] {
            assert_eq!(marked_beside("首頁", language, NONE_TAKEN), first);
            assert_eq!(marked_beside("首頁", language, &[first]), second);
        }
    }

    /// Titles one side marked are read by the other: both have to say it alike.
    #[test]
    fn the_mark_is_worded_as_the_desktop_words_it() {
        for (language, texts) in [
            (
                Language::En,
                include_str!("../../../../../apps/desktop/src/i18n/locales/en/workspace.json"),
            ),
            (
                Language::ZhTw,
                include_str!("../../../../../apps/desktop/src/i18n/locales/zh-TW/workspace.json"),
            ),
            (
                Language::ZhCn,
                include_str!("../../../../../apps/desktop/src/i18n/locales/zh-CN/workspace.json"),
            ),
            (
                Language::Ja,
                include_str!("../../../../../apps/desktop/src/i18n/locales/ja/workspace.json"),
            ),
        ] {
            let texts: Value = serde_json::from_str(texts).unwrap();
            let wording = texts["chat"]["rewind"]["originalTitle"].as_str().unwrap();
            let desktops = |number: &str| {
                wording
                    .replace("{number, plural, =1 {} other { #}}", number)
                    .replace("{title}", "Home")
            };
            let first = desktops("");
            assert_eq!(marked_beside("Home", language, NONE_TAKEN), first);
            assert_eq!(
                marked_beside("Home", language, &[first.as_str()]),
                desktops(" 2")
            );
        }
    }

    #[test]
    fn counts_on_while_the_name_is_taken() {
        let taken = [
            "（回退前）首页",
            "（回退前 2）首页",
            "（回退前 4）首页",
            "首页",
        ];
        assert_eq!(
            marked_beside("首页", Language::ZhCn, &taken),
            "（回退前 3）首页"
        );
        // Another language's mark is another name.
        assert_eq!(
            marked_beside("首页", Language::ZhTw, &taken),
            "（倒回前）首页"
        );
    }

    #[test]
    fn a_mark_of_any_language_comes_off_and_never_goes_on_twice() {
        for language in Language::ALL {
            for number in [1, 2, 9, 10, 123] {
                let title = format!("{}Fix the login", mark_of(number, *language));
                assert_eq!(unmarked(&title), "Fix the login", "{title}");
                assert_eq!(
                    marked_beside(&title, Language::Ja, NONE_TAKEN),
                    "（巻き戻し前）Fix the login"
                );
            }
        }
    }

    #[test]
    fn what_only_looks_like_a_mark_stays() {
        for title in [
            "",
            "首頁",
            "備份（倒回前）",
            "倒回前的備份",
            "（倒回前的備份）",
            "（倒回前 二）首頁",
            "（倒回前 ）首頁",
            "（倒回前2）首頁",
            "（草稿 2）整理",
            "(Before rewinding) Fix",
            "(Before rewind)Fix",
            "(before rewind) Fix",
        ] {
            assert_eq!(unmarked(title), title);
        }
    }

    #[test]
    fn a_title_too_long_loses_its_end_and_keeps_the_mark() {
        let named = marked_beside(&"😀".repeat(300), Language::ZhCn, NONE_TAKEN);
        assert_eq!(named.chars().count(), MAX_CONVERSATION_TITLE);
        assert!(named.starts_with("（回退前）😀"));
        assert!(named.ends_with("😀…"));
        // A longer mark takes its room from the title.
        let second = marked_beside(&"😀".repeat(300), Language::ZhCn, &[named.as_str()]);
        assert_eq!(second.chars().count(), MAX_CONVERSATION_TITLE);
        assert!(second.starts_with("（回退前 2）😀"));
        assert!(second.ends_with("😀…"));

        let mark = mark_of(1, Language::En);
        let fits = "字".repeat(MAX_CONVERSATION_TITLE - mark.chars().count());
        assert_eq!(
            marked_beside(&fits, Language::En, NONE_TAKEN),
            format!("{mark}{fits}")
        );
    }

    #[test]
    fn a_title_of_several_lines_becomes_one_the_list_keeps() {
        assert_eq!(
            marked_beside(" two\r\nlines\u{7} ", Language::ZhTw, NONE_TAKEN),
            "（倒回前）two lines"
        );
    }
}
