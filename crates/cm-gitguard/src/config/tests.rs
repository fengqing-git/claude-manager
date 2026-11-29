//! The parser against git's behavior (see the cases probed in docs/git-guard.md), plus
//! properties of taking entries out.

use proptest::prelude::*;

use super::parse::{Entry, NameParts, ParseError, parse};

fn pairs(source: &[u8]) -> Vec<(String, Option<String>)> {
    parse(source)
        .unwrap_or_else(|error| panic!("{error}: {:?}", String::from_utf8_lossy(source)))
        .into_iter()
        .map(|entry| {
            (
                String::from_utf8_lossy(&entry.name).into_owned(),
                entry
                    .value
                    .map(|value| String::from_utf8_lossy(&value).into_owned()),
            )
        })
        .collect()
}

fn one(source: &[u8]) -> (String, Option<String>) {
    let mut all = pairs(source);
    assert_eq!(all.len(), 1, "{all:?}");
    all.remove(0)
}

fn value(source: &[u8]) -> String {
    one(source).1.expect("a value")
}

#[test]
fn lowercases_sections_and_variables_but_not_quoted_subsections() {
    assert_eq!(one(b"[Core]\n\tFsMonitor = 1\n").0, "core.fsmonitor");
    assert_eq!(
        one(b"[remote \"Origin\"]\n\tURL = u\n").0,
        "remote.Origin.url"
    );
    assert_eq!(one(b"[Remote.Origin]\n\tURL = u\n").0, "remote.origin.url");
    assert_eq!(one(b"[a.b \"C\"] Key = v\n").0, "a.b.C.key");
    assert_eq!(one(b"[core \"a\\b\\\"c\"]\n\tk = v\n").0, "core.ab\"c.k");
    assert_eq!(one(b"[core \"\"]\n\tfsmonitor = x\n").0, "core..fsmonitor");
    assert_eq!(one(b"[core\t\"x\"]\n\tk = v\n").0, "core.x.k");
    assert_eq!(one(b"key = before any section\n").0, "key");
}

#[test]
fn cuts_names_and_values_at_nul_like_git() {
    // Git reads this as core.fsmonitor: names are C strings.
    assert_eq!(
        one(b"[core \"fsmonitor\0junk\"] whatever = evil\n"),
        ("core.fsmonitor".to_owned(), Some("evil".to_owned()))
    );
    assert_eq!(value(b"[core]\n\tpager = less\0evil\n"), "less");
    // A NUL in a comment is just part of the comment.
    assert_eq!(value(b"[core]\n\tk = v # c\0omment\n"), "v");
}

#[test]
fn reads_values_like_git() {
    assert_eq!(value(b"[core]\n\teditor = a\\\n b\n"), "a b");
    assert_eq!(value(b"[core]\n\teditor = \"a ; b\" # c\n"), "a ; b");
    assert_eq!(one(b"[core]\n\teditor\n").1, None);
    assert_eq!(value(b"[core]\n\teditor =\n"), "");
    assert_eq!(value(b"[core]\n\tk = a#b\n"), "a");
    assert_eq!(value(b"[core]\n\tk = \"a#b\"\n"), "a#b");
    assert_eq!(value(b"[core]\n\tk = a\\tb\n"), "a\tb");
    assert_eq!(
        value(b"[core]\n\tk=  spaced   value   \n"),
        "spaced   value"
    );
    assert_eq!(value(b"[core]\n\tk = \"a\" \"b\"\n"), "a b");
    assert_eq!(value(b"[core]\n\tk = a\"b c\"d\n"), "ab cd");
    assert_eq!(value(b"[core]\n\tk = \\\"a\n"), "\"a");
    assert_eq!(value(b"[core]\n\tk = a \\\n\tb\n"), "a \tb");
    assert_eq!(value(b"[core]\n\tk = \"a \\\n\tb\"\n"), "a \tb");
    assert_eq!(value(b"[core]\n\tk = a\\"), "a");
    assert_eq!(value(b"[core]\n\tk = a \\\n"), "a ");
    assert_eq!(
        value(b"[core]\n\tk = \xff\xfe\n").as_bytes(),
        "\u{fffd}\u{fffd}".as_bytes()
    );
}

#[test]
fn treats_line_ends_and_carriage_returns_like_git() {
    assert_eq!(value(b"[core]\r\n\tfsmonitor = x\r\n"), "x");
    assert_eq!(value(b"[core]\n\tfsmonitor = x\ry\n"), "x\ry");
    assert_eq!(value(b"[core]\n\tk = \"a\r\"\n"), "a\r");
    assert_eq!(value(b"[core]\n\tk = a\r\n"), "a");
}

#[test]
fn accepts_what_git_accepts_on_odd_lines() {
    assert_eq!(one(b"[core]fsmonitor=x").0, "core.fsmonitor");
    assert_eq!(one(b"\xEF\xBB\xBF[core]\n\tk = v\n").0, "core.k");
    assert_eq!(one(b"[core] [alias] x = !ls\n").0, "alias.x");
    assert_eq!(one(b"[core]\n\t k-2 = v\n").0, "core.k-2");
    assert_eq!(one(b"[core.]\n\tk = 1\n").0, "core..k");
    assert_eq!(one(b"[.core]\n\tk = 1\n").0, ".core.k");
    assert_eq!(one(b"[core]  \t\n\tk = 1\n").0, "core.k");
    assert_eq!(one(b"[core] ; comment\n\tk = 1\n").0, "core.k");
    assert_eq!(one(b"[core]\n\tk = 1\n\t\t\n").0, "core.k");
    assert_eq!(one(b"[core]\n\tk").1, None);
    assert!(pairs(b"").is_empty());
    assert!(pairs(b"# only a comment").is_empty());
}

#[test]
fn rejects_what_git_rejects() {
    for source in [
        &b"[core]\n\tpager = \"less\\000evil\"\n"[..],
        b"[core]\n\teditor = x\\q\n",
        b"[core]\n\tk\0 = v\n",
        b"\0[core]\n",
        b"[core \"x\ny\"]\n",
        b"[core]\n\tk = \"a",
        b"[core",
        b"[core \"x",
        b"[core]\n\t2k = v\n",
        b"[co_re]\n\tk = v\n",
        b"[core \"x\"y]\n\tk = v\n",
        b"[]\n\tk = 1\n",
        b"[core]\n\tk = \"unterminated\n",
        b"\xEF\xBB[core]\n",
        b"[core]\n\tk # no value\n",
    ] {
        assert!(
            parse(source).is_err(),
            "{:?}",
            String::from_utf8_lossy(source)
        );
    }
    assert_eq!(parse(b"[core]\n\n\t2k = v\n"), Err(ParseError { line: 3 }));
}

#[test]
fn spans_cover_whole_lines_only_when_nothing_else_is_on_them() {
    let source = b"[core]\n\teditor = vim # mine\n[alias] st = status\n\tlast = a\\\n b";
    let entries = parse(source).unwrap();
    let text = |entry: &Entry| String::from_utf8_lossy(&source[entry.text.clone()]).into_owned();
    let removal =
        |entry: &Entry| String::from_utf8_lossy(&source[entry.removal.clone()]).into_owned();
    assert_eq!(text(&entries[0]), "editor = vim # mine");
    assert_eq!(removal(&entries[0]), "\teditor = vim # mine\n");
    assert_eq!(text(&entries[1]), "st = status");
    assert_eq!(removal(&entries[1]), "st = status");
    assert_eq!(text(&entries[2]), "last = a\\\n b");
    assert_eq!(removal(&entries[2]), "\tlast = a\\\n b");
}

#[test]
fn splits_names_where_git_looks_them_up() {
    let parts = NameParts::split(b"url.ext::sh -c x.y.insteadof").unwrap();
    assert_eq!(parts.section, b"url");
    assert_eq!(parts.subsection, Some(&b"ext::sh -c x.y"[..]));
    assert_eq!(parts.variable, b"insteadof");
    let parts = NameParts::split(b"core.pager").unwrap();
    assert_eq!(parts.subsection, None);
    assert!(NameParts::split(b"key").is_none());
}

/// Lines that are mostly valid git configuration, with the tricky parts mixed in.
pub(super) fn config_text() -> impl Strategy<Value = Vec<u8>> {
    let name = "[a-zA-Z][a-zA-Z0-9-]{0,5}";
    let subsection = prop::collection::vec(
        prop_oneof![
            "[a-zA-Z .:/~-]{1,4}".prop_map(String::into_bytes),
            Just(b"\\\"".to_vec()),
            Just(b"\\\\".to_vec()),
            Just(b"\\x".to_vec()),
            Just(b"\0".to_vec()),
            Just(b"\xff".to_vec()),
        ],
        0..4,
    )
    .prop_map(|parts| parts.concat());
    let header = prop_oneof![
        name.prop_map(|section| format!("[{section}]").into_bytes()),
        (name, name).prop_map(|(section, sub)| format!("[{section}.{sub}]").into_bytes()),
        (name, subsection).prop_map(|(section, sub)| {
            let mut header = format!("[{section} \"").into_bytes();
            header.extend(sub);
            header.extend_from_slice(b"\"]");
            header
        }),
    ];
    let value = prop::collection::vec(
        prop_oneof![
            "[a-zA-Z0-9/!.:~-]{1,5}".prop_map(String::into_bytes),
            Just(b" ".to_vec()),
            Just(b"\t".to_vec()),
            Just(b"\"".to_vec()),
            Just(b"\\\"".to_vec()),
            Just(b"\\\\".to_vec()),
            Just(b"\\t".to_vec()),
            Just(b"\\n".to_vec()),
            Just(b"\\\n".to_vec()),
            Just(b"\\q".to_vec()),
            Just(b"#".to_vec()),
            Just(b";".to_vec()),
            Just(b"\0".to_vec()),
            Just(b"\r".to_vec()),
        ],
        0..6,
    )
    .prop_map(|parts| parts.concat());
    let separator = prop_oneof![
        Just(&b""[..]),
        Just(&b" = "[..]),
        Just(&b"="[..]),
        Just(&b"\t=  "[..]),
    ];
    let entry =
        ("[ \t]{0,2}", name, separator, value).prop_map(|(indent, key, separator, value)| {
            let mut line = indent.into_bytes();
            line.extend_from_slice(key.as_bytes());
            line.extend_from_slice(separator);
            if !separator.is_empty() {
                line.extend(value);
            }
            line
        });
    let line = prop_oneof![
        3 => entry.clone(),
        1 => header.clone(),
        1 => (header, entry).prop_map(|(header, entry)| [header, b" ".to_vec(), entry].concat()),
        1 => "[#;][ a-z]{0,5}".prop_map(String::into_bytes),
        1 => Just(Vec::new()),
    ];
    let newline = prop_oneof![3 => Just(&b"\n"[..]), 1 => Just(&b"\r\n"[..])];
    (
        any::<bool>(),
        prop::collection::vec((line, newline), 0..10),
        any::<bool>(),
    )
        .prop_map(|(has_mark, lines, ends_with_newline)| {
            let mut text = if has_mark {
                b"\xEF\xBB\xBF".to_vec()
            } else {
                Vec::new()
            };
            let count = lines.len();
            for (index, (line, newline)) in lines.into_iter().enumerate() {
                text.extend(line);
                if ends_with_newline || index + 1 < count {
                    text.extend_from_slice(newline);
                }
            }
            text
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn never_panics_on_arbitrary_bytes(source in prop::collection::vec(any::<u8>(), 0..200)) {
        let _ = parse(&source);
    }

    #[test]
    fn taking_entries_out_leaves_exactly_the_others(
        source in config_text(),
        keep in prop::collection::vec(any::<bool>(), 32),
    ) {
        let Ok(entries) = parse(&source) else {
            return Ok(());
        };
        let mut previous_end = 0;
        for entry in &entries {
            prop_assert!(entry.removal.start >= previous_end);
            prop_assert!(entry.removal.start <= entry.text.start);
            prop_assert!(entry.text.end <= entry.removal.end);
            prop_assert!(source[entry.text.start].is_ascii_alphabetic());
            previous_end = entry.removal.end;
        }
        let mut rewritten = Vec::new();
        let mut copied = 0;
        let mut expected = Vec::new();
        for (index, entry) in entries.iter().enumerate() {
            if keep[index % keep.len()] {
                expected.push((entry.name.clone(), entry.value.clone()));
            } else {
                rewritten.extend_from_slice(&source[copied..entry.removal.start]);
                copied = entry.removal.end;
            }
        }
        rewritten.extend_from_slice(&source[copied..]);
        let reparsed = parse(&rewritten).expect("still valid after taking entries out");
        let found: Vec<_> = reparsed.into_iter().map(|entry| (entry.name, entry.value)).collect();
        prop_assert_eq!(found, expected);
    }
}
