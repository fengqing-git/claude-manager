use proptest::prelude::*;

use super::*;
use crate::text::Text;

fn header(fields: &[(u8, &[u8])]) -> Vec<u8> {
    let mut writer = Writer::with_capacity(64);
    for (number, value) in fields {
        writer.field(*number, value).unwrap();
    }
    writer.into_bytes().to_vec()
}

#[test]
fn reads_known_fields_and_skips_unknown_ignorable_ones() {
    let bytes = header(&[(1, &[7]), (2, b"ab"), (0x90, b"later")]);
    let fields = Fields::parse(&bytes, &[1, 2, 3]).unwrap();
    assert_eq!(fields.required(1, "one").unwrap().u8().unwrap(), 7);
    assert_eq!(fields.required(2, "two").unwrap().bytes(), b"ab");
    assert!(fields.optional(3, "three").is_none());
    assert!(fields.optional(0x90, "later").is_none());
    assert_eq!(
        fields.required(3, "three").err(),
        Some(FormatError::Missing("three"))
    );
}

#[test]
fn refuses_unknown_fields_that_may_not_be_ignored() {
    let bytes = header(&[(1, &[7]), (0x7f, b"must")]);
    assert_eq!(
        Fields::parse(&bytes, &[1]).err(),
        Some(FormatError::UnknownField(0x7f))
    );
}

#[test]
fn refuses_repeated_or_unordered_fields() {
    let repeated = header(&[(1, &[7]), (1, &[8])]);
    assert_eq!(
        Fields::parse(&repeated, &[1]).err(),
        Some(FormatError::FieldOrder(1))
    );
    let unordered = header(&[(2, &[7]), (1, &[8])]);
    assert_eq!(
        Fields::parse(&unordered, &[1, 2]).err(),
        Some(FormatError::FieldOrder(1))
    );
}

#[test]
fn refuses_fields_that_run_past_the_header() {
    let mut bytes = header(&[(1, b"abc")]);
    bytes.pop();
    assert_eq!(
        Fields::parse(&bytes, &[1]).err(),
        Some(FormatError::Truncated { missing: 1 })
    );
}

#[test]
fn integers_must_have_their_exact_width() {
    let bytes = header(&[(1, &[0, 0, 1])]);
    let fields = Fields::parse(&bytes, &[1]).unwrap();
    assert_eq!(
        fields.required(1, "count").unwrap().u16().err(),
        Some(FormatError::Length {
            what: "count",
            actual: 3
        })
    );
}

#[test]
fn text_that_is_not_utf8_is_refused_without_repeating_it() {
    let bytes = header(&[(1, &[0xff, 0xfe])]);
    let fields = Fields::parse(&bytes, &[1]).unwrap();
    let error = fields.required(1, "title").unwrap().text(Text::Free, 10);
    assert!(matches!(
        error,
        Err(FormatError::Utf8 { what: "title", .. })
    ));
}

proptest! {
    #[test]
    fn parsing_arbitrary_bytes_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
        if let Ok(fields) = Fields::parse(&bytes, &[1, 2, 3, 0x81]) {
            for number in [1, 2, 3, 0x81] {
                if let Some(field) = fields.optional(number, "field") {
                    let _ = field.u64();
                    let _ = field.text(Text::Name, 64);
                }
            }
        }
    }
}
