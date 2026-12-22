//! The checks every bridge message shares, as the desktop's `wireValues.ts` makes them: anything
//! of the wrong shape or size reads as `None`. Lengths are UTF-16 units, as JavaScript counts
//! them, so that a line reads the same here as it did there.

use serde_json::{Map, Value};

pub(crate) type Object = Map<String, Value>;

pub(crate) const MAX_TEXT_UNITS: usize = 256 * 1024;
pub(crate) const MAX_NAME_UNITS: usize = 256;
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

pub(crate) fn utf16_len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// The longest start of `text` of at most `limit` UTF-16 units. JavaScript's `slice` may split a
/// pair there; a Rust string cannot hold half a character, so that character goes whole.
pub(crate) fn cut_units(text: &str, limit: usize) -> &str {
    let mut units = 0;
    for (index, c) in text.char_indices() {
        units += c.len_utf16();
        if units > limit {
            return &text[..index];
        }
    }
    text
}

pub(crate) fn has_control(text: &str) -> bool {
    text.chars().any(char::is_control)
}

/// JavaScript's `\s`: Unicode's white space and the byte order mark.
pub(crate) fn is_js_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

pub(crate) fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

/// Any string, cut to `limit` units.
pub(crate) fn text(value: Option<&Value>, limit: usize) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(|text| cut_units(text, limit).to_owned())
}

/// [`text`] with the default bound of 256 Ki units.
pub(crate) fn long_text(value: Option<&Value>) -> Option<String> {
    text(value, MAX_TEXT_UNITS)
}

pub(crate) fn text_or_empty(value: Option<&Value>, limit: usize) -> String {
    text(value, limit).unwrap_or_default()
}

/// A string of 1 to `limit` units, whole.
pub(crate) fn sized(value: Option<&Value>, limit: usize) -> Option<String> {
    let text = value?.as_str()?;
    (!text.is_empty() && utf16_len(text) <= limit).then(|| text.to_owned())
}

/// A string of 1 to 256 units.
pub(crate) fn name(value: Option<&Value>) -> Option<String> {
    sized(value, MAX_NAME_UNITS)
}

/// [`sized`] with no control character in it.
pub(crate) fn plain(value: Option<&Value>, limit: usize) -> Option<String> {
    sized(value, limit).filter(|text| !has_control(text))
}

/// A string of at most `limit` units, empty included.
pub(crate) fn bounded(value: Option<&Value>, limit: usize) -> Option<String> {
    let text = value?.as_str()?;
    (utf16_len(text) <= limit).then(|| text.to_owned())
}

/// Any JSON number; JSON has no infinite ones.
pub(crate) fn number(value: Option<&Value>) -> Option<f64> {
    value?.as_f64()
}

fn is_integral(number: f64) -> bool {
    number.fract() == 0.0
}

/// A safe integer of at least 0, as `Number.isSafeInteger` takes one.
pub(crate) fn count(value: Option<&Value>) -> Option<u64> {
    let number = number(value)?;
    // The value is integral and within 0..=2^53-1, so the cast is exact.
    (is_integral(number) && (0.0..=MAX_SAFE_INTEGER).contains(&number)).then_some(number as u64)
}

/// An integer of at least 0 and at most `max`, as `Number.isInteger` takes one.
pub(crate) fn whole(value: Option<&Value>, max: u64) -> Option<u64> {
    count(value).filter(|count| *count <= max)
}

/// A count read as JavaScript's `slice` reads one: cut toward zero, below zero as zero.
pub(crate) fn clamp_count(number: f64, max: u32) -> u32 {
    // Saturating float-to-int casts are the intent here.
    number.trunc().clamp(0.0, f64::from(max)) as u32
}

pub(crate) fn boolean(value: Option<&Value>) -> Option<bool> {
    value?.as_bool()
}

pub(crate) fn is_true(value: Option<&Value>) -> bool {
    boolean(value) == Some(true)
}

/// JSON `null` or absent: JavaScript's `value == null`.
pub(crate) fn is_nullish(value: Option<&Value>) -> bool {
    value.is_none_or(Value::is_null)
}

/// One of `words`, by its exact spelling on the wire.
pub(crate) fn one_of<T: Copy>(value: Option<&Value>, words: &[(&str, T)]) -> Option<T> {
    let text = value?.as_str()?;
    words
        .iter()
        .find(|(word, _)| *word == text)
        .map(|(_, item)| *item)
}

pub(crate) fn array(value: Option<&Value>) -> Option<&Vec<Value>> {
    value?.as_array()
}

pub(crate) fn object(value: Option<&Value>) -> Option<&Object> {
    value?.as_object()
}

/// An effort by the CLI's own word, which may be one this app does not know, or `auto`.
pub(crate) fn effort(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?;
    cm_chat_proto::is_level_name(text).then(|| text.to_owned())
}

/// `^[0-9a-z-]{1,40}$`: the ids the view gives its own requests.
pub(crate) fn request_id(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?;
    let is_sound = (1..=40).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte.is_ascii_lowercase() || byte == b'-');
    is_sound.then(|| text.to_owned())
}

/// A UUID-shaped session id, either case: the one thing from Linux that reaches a command line.
pub(crate) fn session_id(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?;
    let bytes = text.as_bytes();
    let is_sound = bytes.len() == 36
        && bytes.iter().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => *byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        });
    is_sound.then(|| text.to_owned())
}

/// An absolute Linux path without `..`, control characters or more than 4096 units.
pub(crate) fn guest_path(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?;
    let is_sound = text.starts_with('/')
        && utf16_len(text) <= 4096
        && !has_control(text)
        && !text.split('/').any(|segment| segment == "..");
    is_sound.then(|| text.to_owned())
}

/// A branch's name; `None` for none and for anything that is not one.
pub(crate) fn branch(value: Option<&Value>) -> Option<String> {
    plain(value, 256)
}

/// `^/[\w./-]+$`, ASCII only: a path the app may name to Claude.
pub(crate) fn is_plain_path(path: &str) -> bool {
    path.len() > 1
        && path.starts_with('/')
        && path
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_./-".contains(&byte))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn counts_and_cuts_as_javascript_does() {
        assert_eq!(utf16_len("a😀"), 3);
        assert_eq!(cut_units("a😀b", 2), "a");
        assert_eq!(cut_units("a😀b", 3), "a😀");
        assert_eq!(cut_units("你好", 1), "你");
    }

    #[test]
    fn takes_only_safe_whole_counts() {
        for (value, expected) in [
            (json!(0), Some(0)),
            (json!(5.0), Some(5)),
            (json!(-0.0), Some(0)),
            (json!(1.5), None),
            (json!(-1), None),
            (json!(9_007_199_254_740_992_u64), None),
            (json!("3"), None),
        ] {
            assert_eq!(count(Some(&value)), expected, "{value}");
        }
    }

    #[test]
    fn reads_counts_as_slice_does() {
        assert_eq!(clamp_count(2.7, 100), 2);
        assert_eq!(clamp_count(-3.0, 100), 0);
        assert_eq!(clamp_count(1e12, 100), 100);
    }

    #[test]
    fn takes_any_plain_word_for_an_effort() {
        for word in ["low", "xhigh", "auto", "ultra", "max2", "extra-high"] {
            assert_eq!(effort(Some(&json!(word))).as_deref(), Some(word));
        }
        let long = "x".repeat(21);
        for bad in ["", "High", "-x", "--model", "2x", "a b", "a\nb", &long] {
            assert!(effort(Some(&json!(bad))).is_none(), "{bad:?}");
        }
        assert!(effort(Some(&json!(3))).is_none() && effort(None).is_none());
    }

    #[test]
    fn takes_request_and_session_ids_of_their_shape() {
        assert!(request_id(Some(&json!("f-1"))).is_some());
        for bad in ["F-1", "f_1", "", &"f".repeat(41)] {
            assert!(request_id(Some(&json!(bad))).is_none(), "{bad}");
        }
        assert!(session_id(Some(&json!("33333333-2222-4333-8444-55555555555A"))).is_some());
        assert!(session_id(Some(&json!("--dangerously-skip-permissions"))).is_none());
    }
}
