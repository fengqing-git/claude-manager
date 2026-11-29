//! Reading loosely typed CoreFoundation values (window lists, Accessibility attributes).

#![allow(unsafe_code)]

use objc2_core_foundation::{
    CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, CFURL, CGRect,
};

use super::super::Rect;

pub(super) fn string(value: &CFType) -> Option<String> {
    value.downcast_ref::<CFString>().map(ToString::to_string)
}

pub(super) fn integer(value: &CFType) -> Option<i64> {
    value.downcast_ref::<CFNumber>()?.as_i64()
}

pub(super) fn float(value: &CFType) -> Option<f64> {
    value.downcast_ref::<CFNumber>()?.as_f64()
}

/// A CFBoolean, or a number where zero is false (Accessibility uses both).
pub(super) fn boolean(value: &CFType) -> Option<bool> {
    if let Some(boolean) = value.downcast_ref::<CFBoolean>() {
        return Some(boolean.as_bool());
    }
    integer(value).map(|number| number != 0)
}

/// Text for a value an element shows: strings as they are, numbers and booleans spelled out,
/// URLs as their string. Other kinds (ranges, elements, arrays) have no text.
pub(super) fn display_text(value: &CFType) -> Option<String> {
    if let Some(text) = string(value) {
        return Some(text);
    }
    if let Some(boolean) = value.downcast_ref::<CFBoolean>() {
        return Some(boolean.as_bool().to_string());
    }
    if let Some(number) = value.downcast_ref::<CFNumber>() {
        return number.as_f64().map(format_number);
    }
    if let Some(url) = value.downcast_ref::<CFURL>() {
        return Some(url.string().to_string());
    }
    None
}

/// Whole numbers without a fraction, so a checkbox reads "1" rather than "1.0".
pub(super) fn format_number(number: f64) -> String {
    if number.is_finite() && number.fract() == 0.0 && number.abs() < 1e15 {
        format!("{number:.0}")
    } else {
        number.to_string()
    }
}

/// Cuts `text` to at most `max_chars` characters, marking the cut with an ellipsis.
pub(super) fn truncate(mut text: String, max_chars: usize) -> String {
    if let Some((index, _)) = text.char_indices().nth(max_chars) {
        text.truncate(index);
        text.push('…');
    }
    text
}

/// Looks `key` up in a dictionary whose keys are strings.
pub(super) fn lookup(dictionary: &CFDictionary, key: &CFString) -> Option<CFRetained<CFType>> {
    // SAFETY: the dictionaries read here (window info) are keyed by CFStrings and hold
    // CoreFoundation objects, which is what the cast claims.
    let typed = unsafe { dictionary.cast_unchecked::<CFString, CFType>() };
    typed.get(key)
}

pub(super) fn rect(rect: CGRect) -> Rect {
    Rect {
        x: rect.origin.x,
        y: rect.origin.y,
        width: rect.size.width,
        height: rect.size.height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_whole_numbers_without_a_fraction() {
        assert_eq!(format_number(1.0), "1");
        assert_eq!(format_number(-3.0), "-3");
        assert_eq!(format_number(0.25), "0.25");
        assert_eq!(format_number(f64::NAN), "NaN");
    }

    #[test]
    fn truncates_on_character_boundaries() {
        assert_eq!(truncate("héllo".to_owned(), 2), "hé…");
        assert_eq!(truncate("中文字".to_owned(), 3), "中文字");
        assert_eq!(truncate("😀😀😀".to_owned(), 1), "😀…");
    }
}
