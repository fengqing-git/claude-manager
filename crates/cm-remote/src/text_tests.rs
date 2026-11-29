use pretty_assertions::assert_eq;
use proptest::prelude::*;

use super::*;

/// Line breaks, reordering and hidden characters, each of which could make text read as
/// something it is not.
const DISGUISES: [&str; 12] = [
    "\n",
    "\r",
    "\t",
    "\u{85}",
    "\u{2028}",
    "\u{2029}",
    "\u{202E}",
    "\u{2066}",
    "\u{200E}",
    "\u{200B}",
    "\u{FEFF}",
    "\u{E0041}",
];

#[test]
fn names_refuse_characters_that_could_disguise_them() {
    for good in [
        "Zoe’s iPhone",
        "小米 14",
        "\u{1F469}\u{200D}\u{1F4BB} Studio",
        "می\u{200C}خواهم",
    ] {
        assert!(check_text(good, Text::Name, 64, "name").is_ok(), "{good:?}");
    }
    for bad in ["", " padded", "padded "] {
        assert_eq!(
            check_text(bad, Text::Name, 64, "name"),
            Err(FormatError::Text("name"))
        );
    }
    for disguise in DISGUISES {
        let name = format!("Zoe{disguise}iPhone");
        assert_eq!(
            check_text(&name, Text::Name, 64, "name"),
            Err(FormatError::Text("name")),
            "{disguise:?}"
        );
    }
    assert!(matches!(
        check_text(&"a".repeat(65), Text::Name, 64, "name"),
        Err(FormatError::TooLong { .. })
    ));
}

#[test]
fn shown_text_may_be_empty_or_spaced_but_never_disguised() {
    for good in [
        "",
        " 等你核准：pnpm test -- auth · Work ",
        "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467} done",
    ] {
        assert!(
            check_text(good, Text::Shown, 256, "title").is_ok(),
            "{good:?}"
        );
    }
    for disguise in DISGUISES {
        let title = format!("Approve{disguise} rm -rf");
        assert_eq!(
            check_text(&title, Text::Shown, 256, "title"),
            Err(FormatError::Text("title")),
            "{disguise:?}"
        );
    }
}

#[test]
fn identifiers_take_only_what_the_server_takes() {
    assert!(check_text("aZ09._-", Text::Identifier, 64, "id").is_ok());
    for bad in ["", "a b", "a+b", "a/b", "a:b", "a=", "é", "a~b"] {
        assert_eq!(
            check_text(bad, Text::Identifier, 64, "id"),
            Err(FormatError::Text("id")),
            "{bad:?}"
        );
    }
}

#[test]
fn tokens_are_printable_ascii() {
    assert!(check_text("conversation.list", Text::Token, 128, "method").is_ok());
    assert!(check_text("1.2.3-beta+5", Text::Token, 32, "version").is_ok());
    for bad in ["", "two words", "é", "tab\t"] {
        assert!(check_text(bad, Text::Token, 128, "method").is_err());
    }
}

#[test]
fn fit_text_drops_disguises_and_cuts_on_a_character_boundary() {
    assert_eq!(fit_text("short", 10), "short");
    assert_eq!(fit_text("abcdef", 5), "ab…");
    assert_eq!(fit_text("界界界", 7), "界…");
    assert_eq!(fit_text("界界", 2), "");
    assert_eq!(fit_text("ab cd", 4), "a…");
    assert!(fit_text(&"界".repeat(500), 256).len() <= 256);

    assert_eq!(fit_text("  Zoe\u{202E}enohPi \n", 64), "ZoeenohPi");
    assert_eq!(fit_text("first\r\n\tsecond", 64), "first second");
    assert_eq!(fit_text("a\u{200B}b\u{2028}c", 64), "ab c");
    assert_eq!(
        fit_text("\u{1F469}\u{200D}\u{1F4BB} Studio", 64),
        "\u{1F469}\u{200D}\u{1F4BB} Studio"
    );
    assert_eq!(fit_text("\u{202E}\n ", 64), "");
}

#[test]
fn cut_text_cleans_like_fit_text_but_leaves_the_mark_to_the_reader() {
    assert_eq!(cut_text("short", 10), ("short".to_owned(), false));
    assert_eq!(cut_text("abcdef", 5), ("abcde".to_owned(), true));
    assert_eq!(cut_text("界界界", 7), ("界界".to_owned(), true));
    assert_eq!(cut_text("ab cd", 3), ("ab".to_owned(), true));
    assert_eq!(cut_text("界", 2), (String::new(), true));
    assert_eq!(
        cut_text("  rm\u{202E}txt.exe\n-rf  ", 64),
        ("rmtxt.exe -rf".to_owned(), false)
    );
    assert_eq!(cut_text("\u{202E}\n ", 64), (String::new(), false));
}

proptest! {
    #[test]
    fn cut_text_always_passes_the_checks(text in any::<String>(), limit in 0usize..80) {
        let (cut, is_cut) = cut_text(&text, limit);
        prop_assert!(cut.len() <= limit);
        prop_assert!(check_text(&cut, Text::Shown, limit, "text").is_ok());
        if !is_cut {
            prop_assert_eq!(cut, fit_text(&text, limit));
        }
    }
}

proptest! {
    #[test]
    fn fitted_text_always_passes_the_checks(text in any::<String>(), limit in 0usize..80) {
        let fitted = fit_text(&text, limit);
        prop_assert!(fitted.len() <= limit);
        prop_assert!(check_text(&fitted, Text::Shown, limit, "text").is_ok());
        if !fitted.is_empty() {
            prop_assert!(check_text(&fitted, Text::Name, limit, "name").is_ok());
        }
    }

    #[test]
    fn text_that_already_fits_is_left_as_it_is(text in "[a-zA-Z0-9 界’\u{1F469}\u{200D}\u{1F4BB}]{0,40}") {
        let trimmed = text.trim();
        prop_assert_eq!(fit_text(trimmed, 256), trimmed);
    }
}
