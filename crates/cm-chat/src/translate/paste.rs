//! The marks Claude Code writes around what was pasted into its box, in what it sends and in its
//! record: `<pasted_content id="…">` and its end, each on a line of its own, with the same four
//! hexadecimal digits. The same words typed or pasted by a person it escapes
//! (`<\pasted_content …>`), so these are never theirs. The guest's `history.py` has the same rule.

use std::borrow::Cow;

const OPENING: &str = "<pasted_content id=\"";
const CLOSING: &str = "\n</pasted_content id=\"";
/// The rest of either mark, after its digits.
const REST: &str = "\">";
const DIGITS: usize = 4;
/// Opening marks without an end, looked at in one text: each is a search to the text's end.
const MAX_UNENDED: usize = 16;

/// What was pasted: where its marks are in the text, and what they hold.
struct Paste<'a> {
    start: usize,
    words: &'a str,
    end: usize,
}

/// The digits of the opening mark at `start`, when it is one and has its line for itself.
fn opening_at(text: &str, start: usize) -> Option<&str> {
    let after = &text[start + OPENING.len()..];
    let digits = after.get(..DIGITS)?;
    let is_mark = digits
        .bytes()
        .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        && after[DIGITS..]
            .strip_prefix(REST)
            .is_some_and(|rest| rest.starts_with('\n'));
    let is_on_its_line = start == 0 || text[..start].ends_with('\n');
    (is_mark && is_on_its_line).then_some(digits)
}

/// The paste whose opening mark, with these digits, is at `start`.
fn paste_at<'a>(text: &'a str, start: usize, digits: &str) -> Option<Paste<'a>> {
    let words_at = start + OPENING.len() + DIGITS + REST.len() + "\n".len();
    let closing = format!("{CLOSING}{digits}{REST}");
    let length = text[words_at..].find(&closing)?;
    let end = words_at + length + closing.len();
    let is_on_its_line = end == text.len() || text[end..].starts_with('\n');
    is_on_its_line.then(|| Paste {
        start,
        words: &text[words_at..words_at + length],
        end,
    })
}

fn pastes(text: &str) -> Vec<Paste<'_>> {
    let mut found = Vec::new();
    let (mut at, mut unended) = (0, 0);
    while let Some(next) = text[at..].find(OPENING) {
        let start = at + next;
        at = start + OPENING.len();
        let Some(digits) = opening_at(text, start) else {
            continue;
        };
        if let Some(paste) = paste_at(text, start, digits) {
            at = paste.end;
            found.push(paste);
            continue;
        }
        unended += 1;
        if unended == MAX_UNENDED {
            break;
        }
    }
    found
}

/// A person's message without those marks, and every character they hold. What was typed before a
/// paste ends where its words do, with one blank line behind it: by that the page and the phone
/// tell where the next of several messages in a row begins. A paste that only says again, word for
/// word, all that stands before it is told once: a message that Claude Code's box was slow to take
/// was pasted beside it.
pub fn without_paste_marks(message: &str) -> Cow<'_, str> {
    let text = message.trim();
    let pastes = pastes(text);
    let Some(last) = pastes.last() else {
        return Cow::Borrowed(message);
    };
    let (mut words, mut at, mut before) = (String::with_capacity(text.len()), 0, 0);
    for paste in &pastes {
        let typed = text[at..paste.start].trim_end();
        words.push_str(typed);
        if at > 0 || !typed.is_empty() {
            words.push_str("\n\n");
        }
        before = words.len();
        words.push_str(paste.words);
        at = paste.end;
    }
    words.push_str(&text[at..]);
    let first = words[..before].trim();
    if at == text.len() && !first.is_empty() && first == last.words.trim() {
        return Cow::Owned(first.to_owned());
    }
    if words.trim().is_empty() {
        return Cow::Borrowed(message);
    }
    Cow::Owned(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pasted(words: &str) -> String {
        format!("\n\n<pasted_content id=\"d590\">\n{words}\n</pasted_content id=\"d590\">\n")
    }

    #[test]
    fn takes_claude_codes_marks_off_and_nothing_else() {
        let log = "Traceback\n\n  File \"a.py\"\n    x";
        for (text, words) in [
            (pasted(log), log.to_owned()),
            (pasted(log).trim().to_owned(), log.to_owned()),
            (format!("why? {}", pasted(log)), format!("why?\n\n{log}")),
            (
                format!("why?\n\n\n{}", pasted(log)),
                format!("why?\n\n{log}"),
            ),
            (format!("{}\n why?", pasted(log)), format!("{log}\n\n why?")),
            (
                format!("first {}{}\nthen", pasted("a\nb\nc"), pasted(log)),
                format!("first\n\na\nb\nc\n\n{log}\n\nthen"),
            ),
            (
                format!("{}{}", pasted("a \n"), pasted(log)),
                format!("a \n\n\n{log}"),
            ),
            (pasted("\n    indented\n"), "\n    indented\n".to_owned()),
            (pasted("a\r\nb"), "a\r\nb".to_owned()),
            (
                pasted("說 <\\pasted_content id=\"d590\"> 怎麼寫"),
                "說 <\\pasted_content id=\"d590\"> 怎麼寫".to_owned(),
            ),
        ] {
            assert_eq!(without_paste_marks(&text), words, "{text}");
        }
    }

    #[test]
    fn tells_a_message_pasted_beside_itself_once() {
        for words in ["Fix the login", "先跑測試\n\n再合併", "[Image #1] look"] {
            for text in [
                format!("{words}{}", pasted(words)),
                format!("{words} {}", pasted(&format!(" {words} "))),
                format!("{}{}", pasted(words), pasted(words)),
            ] {
                assert_eq!(without_paste_marks(&text), words, "{text}");
            }
        }
    }

    #[test]
    fn tells_both_where_a_single_character_differs() {
        for (before, words) in [
            ("Fix the login", "Fix the login."),
            ("Fix the login.", "Fix the login"),
            ("Fix the login", "Fix the  login"),
            ("Fix the login", "fix the login"),
            ("And the docs\n\nFix the login", "Fix the login"),
            ("Fix the login\n\nAnd the docs", "Fix the login"),
        ] {
            let text = format!("{before} {}", pasted(words));
            assert_eq!(
                without_paste_marks(&text),
                format!("{before}\n\n{words}"),
                "{text}"
            );
        }
        let more = format!("Fix it{}\nand the docs", pasted("Fix it"));
        assert_eq!(
            without_paste_marks(&more),
            "Fix it\n\nFix it\n\nand the docs"
        );
    }

    #[test]
    fn leaves_what_is_not_claude_codes_as_it_is() {
        let marks = pasted("mine");
        let marks = marks.trim();
        for text in [
            "Fix the login \n".to_owned(),
            String::new(),
            format!("why do I see {marks}"),
            marks.replace("</pasted_content id=\"d590\">", "</pasted_content>"),
            marks.replace(
                "</pasted_content id=\"d590\">",
                "</pasted_content id=\"d591\">",
            ),
            marks.replace("d590", "mine"),
            marks.replace("d590", "d5901"),
            marks.replace("d590", "D590"),
            marks.replace("d590", "中文"),
            marks.replace(">\nmine", ">mine"),
            marks.replace("mine\n", "mine"),
            format!("{marks} and more"),
            marks.replace('<', "<\\"),
            marks[..marks.len() - 3].to_owned(),
            "<pasted_content id=\"d5".to_owned(),
            "<pasted_content id=\"d590\" path=\"/w/log.txt\">\nmine\n</pasted_content id=\"d590\">"
                .to_owned(),
            pasted("\n \n"),
        ] {
            assert_eq!(without_paste_marks(&text), text);
        }
    }

    /// Without the bound on searches this one would not end.
    #[test]
    fn a_text_of_marks_without_an_end_holds_nothing_up() {
        let marks: String = (0..200_000)
            .map(|at: u32| format!("<pasted_content id=\"{:04x}\">\n", at % 0x10000))
            .collect();
        assert!(without_paste_marks(&marks) == marks);
    }
}
