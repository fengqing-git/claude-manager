//! What a transcript keeps of untrusted output: text cut to a limit with its start and end,
//! JSON with its long strings cut, and terminal control sequences gone. Only colours (SGR)
//! may stay, in tool output and plain program output; links, titles and clipboard writes
//! (OSC, which also carries sign-in links) never do.

use serde_json::{Map, Value};

/// Longest message, thinking or report kept.
pub(in crate::team) const MAX_TEXT: usize = 64 * 1024;
/// Longest tool result kept.
pub(in crate::team) const MAX_OUTPUT: usize = 24 * 1024;
/// Longest string inside a tool's input, such as a file a `Write` call writes.
pub(in crate::team) const MAX_INPUT_STRING: usize = 16 * 1024;
/// Longest line of plain output kept.
pub(in crate::team) const MAX_LINE: usize = 4 * 1024;
/// Most array items or object fields kept at each level of a tool's input.
const MAX_ITEMS: usize = 200;
const MAX_DEPTH: usize = 8;

/// `text` without control characters (line breaks and tabs stay), cut to `limit` characters.
pub(in crate::team) fn text(text: &str, limit: usize) -> String {
    cut(&clean(text, false), limit)
}

/// Like [`text`], keeping colours for output a terminal would show.
pub(in crate::team) fn output(text: &str, limit: usize) -> String {
    cut(&clean(text, true), limit)
}

/// At most `limit` characters: the start and the end, with a marker between them.
pub(in crate::team) fn cut(text: &str, limit: usize) -> String {
    let count = text.chars().count();
    if count <= limit {
        return text.to_owned();
    }
    let marker = format!("\n… {} characters left out …\n", count - limit);
    let room = limit.saturating_sub(marker.chars().count());
    let head = room * 2 / 3;
    let tail = room - head;
    let mut kept: String = text.chars().take(head).collect();
    kept.push_str(&marker);
    kept.extend(text.chars().skip(count - tail));
    kept
}

/// A tool's input with every string cleaned and cut, and each level bounded.
pub(in crate::team) fn value(input: &Value) -> Value {
    bounded(input, 0)
}

fn bounded(value: &Value, depth: usize) -> Value {
    match value {
        Value::String(text) => Value::String(cut(&clean(text, false), MAX_INPUT_STRING)),
        Value::Array(items) if depth < MAX_DEPTH => Value::Array(
            items
                .iter()
                .take(MAX_ITEMS)
                .map(|item| bounded(item, depth + 1))
                .collect(),
        ),
        Value::Object(fields) if depth < MAX_DEPTH => Value::Object(
            fields
                .iter()
                .take(MAX_ITEMS)
                .map(|(key, field)| (clean(key, false), bounded(field, depth + 1)))
                .collect::<Map<String, Value>>(),
        ),
        Value::Array(_) | Value::Object(_) => Value::Null,
        other => other.clone(),
    }
}

/// Without control characters but line breaks and tabs; escape sequences removed whole, all
/// but colour changes when `keeps_colours`.
pub(in crate::team) fn clean(text: &str, keeps_colours: bool) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '\u{1b}' => escape(&mut characters, &mut kept, keeps_colours),
            '\u{9b}' => csi(&mut characters, &mut kept, keeps_colours, "\u{9b}"),
            // C1 strings: OSC, DCS, SOS, PM, APC.
            '\u{9d}' | '\u{90}' | '\u{98}' | '\u{9e}' | '\u{9f}' => skip_string(&mut characters),
            '\n' | '\t' => kept.push(character),
            '\r' => {
                // A lone carriage return redraws the line; as text it starts a new one.
                if characters.peek() != Some(&'\n') {
                    kept.push('\n');
                }
            }
            other if other.is_control() => {}
            other => kept.push(other),
        }
    }
    kept
}

fn escape(
    characters: &mut std::iter::Peekable<std::str::Chars<'_>>,
    kept: &mut String,
    keeps_colours: bool,
) {
    match characters.next() {
        Some('[') => csi(characters, kept, keeps_colours, "\u{1b}["),
        Some(']' | 'P' | 'X' | '^' | '_') => skip_string(characters),
        // Two-character sequences, and the intermediate bytes of longer ones.
        Some(next) if ('\u{20}'..='\u{2f}').contains(&next) => {
            for following in characters.by_ref() {
                if !('\u{20}'..='\u{2f}').contains(&following) {
                    break;
                }
            }
        }
        _ => {}
    }
}

/// `ESC [ parameters final`: kept only when it sets colours and `keeps_colours`.
fn csi(
    characters: &mut std::iter::Peekable<std::str::Chars<'_>>,
    kept: &mut String,
    keeps_colours: bool,
    start: &str,
) {
    let mut body = String::new();
    for character in characters.by_ref() {
        if ('\u{40}'..='\u{7e}').contains(&character) {
            let is_colour = character == 'm'
                && body.len() <= 64
                && body
                    .chars()
                    .all(|part| part.is_ascii_digit() || part == ';');
            if keeps_colours && is_colour {
                kept.push_str(start);
                kept.push_str(&body);
                kept.push('m');
            }
            return;
        }
        if body.len() > 256 {
            return;
        }
        body.push(character);
    }
}

/// Up to and including the string terminator: BEL, `ESC \` or ST.
fn skip_string(characters: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    while let Some(character) = characters.next() {
        match character {
            '\u{7}' | '\u{9c}' => return,
            '\u{1b}' if characters.peek() == Some(&'\\') => {
                characters.next();
                return;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn long_text_keeps_its_start_and_end() {
        let long = format!("START{}END", "界".repeat(10_000));
        let kept = cut(&long, 1000);
        assert_eq!(kept.chars().count(), 1000);
        assert!(kept.starts_with("START") && kept.ends_with("END"));
        assert!(kept.contains("characters left out"));
        assert_eq!(cut("short", 1000), "short");
    }

    #[test]
    fn links_titles_and_clipboard_writes_never_stay() {
        let said = "a\u{1b}]8;;https://x.test/?token=s3cret\u{7}link\u{1b}]8;;\u{7} \
                    \u{1b}]52;c;c2VjcmV0\u{1b}\\b\u{1b}]7701;tok\u{9c}c\u{1b}[2J\u{1b}[31mred\u{1b}[0m";
        assert_eq!(clean(said, false), "alink bcred");
        assert_eq!(clean(said, true), "alink bc\u{1b}[31mred\u{1b}[0m");
    }

    #[test]
    fn control_characters_go_and_carriage_returns_break_lines() {
        assert_eq!(clean("a\u{0}b\u{8}c\r\nd\re\tf", false), "abc\nd\ne\tf");
    }

    #[test]
    fn tool_input_strings_are_cut_and_levels_bounded() {
        let input = json!({
            "file_path": "/r/a.rs",
            "content": "x".repeat(MAX_INPUT_STRING * 3),
            "deep": [[[[[[[[[["too deep"]]]]]]]]]],
            "list": (0..500).collect::<Vec<_>>(),
        });
        let kept = value(&input);
        assert_eq!(kept["file_path"], "/r/a.rs");
        assert_eq!(
            kept["content"].as_str().unwrap().chars().count(),
            MAX_INPUT_STRING
        );
        assert_eq!(kept["list"].as_array().unwrap().len(), MAX_ITEMS);
        assert!(kept["deep"].to_string().len() < 40);
    }
}
