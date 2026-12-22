//! What a notification says a reply came to: the last of its lines that says anything, without
//! Markdown's marks, as the phones' apps word it.

use std::borrow::Cow;

use cm_proto::chat::limits::{MAX_LINE_CHARS, cut_chars};
use cm_proto::chat::{ChatItem, ItemBody};

/// The last line of Claude's newest words, at most [`MAX_LINE_CHARS`].
pub(super) fn last_line(items: &[ChatItem]) -> Option<String> {
    items
        .iter()
        .rev()
        .find_map(|item| match &item.body {
            ItemBody::Assistant { text, .. } => text.lines().rev().find_map(plain),
            _ => None,
        })
        .map(|line| cut_chars(&line, MAX_LINE_CHARS).to_owned())
}

/// The last `count` lines of Claude's newest words, each at most [`MAX_LINE_CHARS`].
pub(super) fn last_lines(items: &[ChatItem], count: usize) -> Option<String> {
    items.iter().rev().find_map(|item| match &item.body {
        ItemBody::Assistant { text, .. } => {
            let mut lines: Vec<String> = text
                .lines()
                .rev()
                .filter_map(plain)
                .take(count)
                .map(|line| cut_chars(&line, MAX_LINE_CHARS).to_owned())
                .collect();
            lines.reverse();
            (!lines.is_empty()).then(|| lines.join("\n"))
        }
        _ => None,
    })
}

/// `line` in plain words; none of one that only fences, rules off or frames.
fn plain(line: &str) -> Option<String> {
    let line = line.trim();
    if line.starts_with("```") || line.starts_with("~~~") || !says_anything(line) {
        return None;
    }
    let words = if line.len() > 2 && line.starts_with('|') {
        let cells = line.trim_matches('|').split('|').map(inline);
        let cells: Vec<String> = cells.filter(|cell| !cell.is_empty()).collect();
        cells.join(" · ")
    } else {
        inline(unmarked(line))
    };
    says_anything(&words).then_some(words)
}

/// Whether `line` is more than punctuation and lines drawn.
fn says_anything(line: &str) -> bool {
    line.chars().any(|character| {
        !character.is_ascii_punctuation()
            && !character.is_whitespace()
            && !matches!(character, '\u{2010}'..='\u{2015}' | '\u{2500}'..='\u{257F}' | '\u{2022}' | '\u{B7}')
    })
}

/// `line` without what makes it a heading, a quote or an item of a list.
fn unmarked(line: &str) -> &str {
    let mut rest = line;
    while let Some((mark, after)) = rest.split_once([' ', '\t']) {
        let is_heading =
            mark.len() <= 6 && !mark.is_empty() && mark.bytes().all(|byte| byte == b'#');
        let digits = mark.trim_end_matches(['.', ')']);
        let is_number = digits.len() + 1 == mark.len()
            && (1..=3).contains(&digits.len())
            && digits.bytes().all(|byte| byte.is_ascii_digit());
        if !is_heading && !is_number && !matches!(mark, "-" | "*" | "+" | ">") {
            break;
        }
        rest = after.trim_start();
    }
    let boxed = ["[ ] ", "[x] ", "[X] "];
    let found = boxed.iter().find_map(|mark| rest.strip_prefix(mark));
    found.map_or(rest, str::trim_start)
}

/// `words` without the marks inside a line: bold, code, struck out, and where a link goes.
fn inline(words: &str) -> String {
    let words = words.replace("**", "").replace("~~", "").replace('`', "");
    unlinked(words.trim()).into_owned()
}

/// Each `[words](place)` as its words alone.
fn unlinked(line: &str) -> Cow<'_, str> {
    let Some(middle) = line.find("](") else {
        return Cow::Borrowed(line);
    };
    let (before, after) = (&line[..middle], &line[middle + 2..]);
    let (Some(open), Some(close)) = (before.rfind('['), after.find(')')) else {
        return Cow::Borrowed(line);
    };
    let ahead = before[..open].strip_suffix('!').unwrap_or(&before[..open]);
    let rest = unlinked(&after[close + 1..]);
    Cow::Owned(format!("{ahead}{}{rest}", &before[open + 1..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str) -> ChatItem {
        ChatItem {
            id: "a".into(),
            order: 1,
            at: "2026-11-21T08:00:00Z".parse().unwrap(),
            fallback: None,
            body: ItemBody::Assistant {
                text: text.into(),
                text_total: None,
                is_streaming: false,
            },
        }
    }

    fn line(text: &str) -> Option<String> {
        last_line(&[said(text)])
    }

    #[test]
    fn a_line_that_only_fences_or_frames_is_passed_over() {
        for text in [
            "跑 just check。\n```",
            "跑 just check。\n```\n```\n~~~",
            "跑 just check。\n\n---\n",
            "跑 just check。\n***\n___\n===",
            "跑 just check。\n| --- | :-: |",
            "跑 just check。\n|---|---|\n+----+\n└──────┘",
            "跑 just check。\n  —— \n·",
            "跑 just check。\n}\n```rust",
        ] {
            assert_eq!(line(text).as_deref(), Some("跑 just check。"), "{text}");
        }
        assert_eq!(line("```\n---\n"), None);
        assert_eq!(
            last_line(&[said("說完了"), said("---")]).as_deref(),
            Some("說完了")
        );
        assert_eq!(line("好了\n\u{1F44D}").as_deref(), Some("\u{1F44D}"));
    }

    #[test]
    fn markdowns_marks_go_and_its_words_stay() {
        for (text, plain) in [
            (
                "| 一週卡片的版面 | **設計** | 進行中 |",
                "一週卡片的版面 · 設計 · 進行中",
            ),
            ("- [ ] **派工** `app.txt`", "派工 app.txt"),
            ("- [x] 完成", "完成"),
            ("### 結論", "結論"),
            ("> - 1. 下一步", "下一步"),
            ("2) ~~舊的~~ 新的", "舊的 新的"),
            (
                "看 [說明](https://example.com/a) 與 ![圖](b.png)。",
                "看 說明 與 圖。",
            ),
            (" 2*3 還是 a|b？ ", "2*3 還是 a|b？"),
            ("在 __init__.py 與 a_b_c", "在 __init__.py 與 a_b_c"),
            ("array[0](x 沒有結尾", "array[0](x 沒有結尾"),
            ("-1 度", "-1 度"),
            ("#42 修好了", "#42 修好了"),
            ("2026. 12 月", "2026. 12 月"),
        ] {
            assert_eq!(line(text).as_deref(), Some(plain), "{text}");
        }
    }
}
