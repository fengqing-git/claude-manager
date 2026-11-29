//! Text as `history.py` handles it: Python's white space and `str()`, and its `clean`.

use serde_json::Value;

use crate::title::is_control;

/// Python's `str.isspace`, which also counts the information separators.
pub(crate) fn is_py_space(character: char) -> bool {
    character.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&character)
}

/// Python's `str.strip()`.
pub(crate) fn py_trim(text: &str) -> &str {
    text.trim_matches(is_py_space)
}

/// The first `limit` characters of `text`.
pub(crate) fn first_chars(text: &str, limit: usize) -> &str {
    match text.char_indices().nth(limit) {
        Some((end, _)) => &text[..end],
        None => text,
    }
}

/// `history.py`'s `clean`: without control characters other than tabs and line breaks, and at
/// most `limit` characters.
pub(crate) fn clean(text: &str, limit: usize) -> String {
    text.chars()
        .filter(|c| !is_control(*c))
        .take(limit)
        .collect()
}

/// Python's `str()` of a JSON value, as far as the CLI's ids ever need it.
pub(crate) fn py_str(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => "None".to_owned(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(true)) => "True".to_owned(),
        Some(Value::Bool(false)) => "False".to_owned(),
        Some(other) => other.to_string(),
    }
}

/// 1 to `max` of `[A-Za-z0-9_-]`: safe in an item id and as a file name's part.
pub(crate) fn is_plain_name(text: &str, max: usize) -> bool {
    (1..=max).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn strips_as_python_does() {
        assert_eq!(py_trim("\u{1f} a \u{85}"), "a");
        assert_eq!(clean("a\u{1b}b\tc\n", 10), "ab\tc\n");
        assert_eq!(clean("你好嗎", 2), "你好");
        assert_eq!(first_chars("你好嗎", 2), "你好");
    }

    #[test]
    fn says_ids_as_python_does() {
        assert_eq!(py_str(None), "None");
        assert_eq!(py_str(Some(&json!(null))), "None");
        assert_eq!(py_str(Some(&json!("t1"))), "t1");
        assert_eq!(py_str(Some(&json!(true))), "True");
        assert_eq!(py_str(Some(&json!(12))), "12");
        assert!(is_plain_name("toolu_01-x", 100));
        assert!(!is_plain_name("../x", 100));
        assert!(!is_plain_name("", 100));
    }
}
