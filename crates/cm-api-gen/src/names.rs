//! Names as WIT writes them: lowercase words joined by hyphens.

use std::borrow::Cow;

/// Names WIT reads as its own words unless a `%` comes before them.
const KEYWORDS: [&str; 43] = [
    "as",
    "async",
    "bool",
    "borrow",
    "char",
    "constructor",
    "enum",
    "error-context",
    "export",
    "f32",
    "f64",
    "flags",
    "from",
    "func",
    "future",
    "import",
    "include",
    "interface",
    "list",
    "map",
    "option",
    "own",
    "package",
    "record",
    "resource",
    "result",
    "s16",
    "s32",
    "s64",
    "s8",
    "static",
    "stream",
    "string",
    "tuple",
    "type",
    "u16",
    "u32",
    "u64",
    "u8",
    "use",
    "variant",
    "with",
    "world",
];

/// `fiveHour`, `InstanceQuota`, `name_taken` and `image/png` in WIT's words.
pub fn kebab(name: &str) -> String {
    let characters: Vec<char> = name.chars().collect();
    let mut kebab = String::new();
    for (index, &c) in characters.iter().enumerate() {
        if !c.is_alphanumeric() {
            kebab.push('-');
            continue;
        }
        let before = index.checked_sub(1).map(|index| characters[index]);
        let starts_word = c.is_uppercase()
            && before.is_some_and(|before| {
                let ends_acronym = before.is_uppercase()
                    && characters
                        .get(index + 1)
                        .is_some_and(|next| next.is_lowercase());
                before.is_lowercase() || before.is_ascii_digit() || ends_acronym
            });
        if starts_word {
            kebab.push('-');
        }
        kebab.extend(c.to_lowercase());
    }
    kebab
}

/// A name told apart by its letters and digits alone, so that Rust's `cost_usd` is the wire's
/// `costUsd`.
pub fn comparable(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Whether WIT takes it as a name, a `%` before its own words aside.
pub fn is_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.split('-').all(|word| {
            !word.is_empty()
                && word
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        })
}

/// The name as it stands in a WIT file.
pub fn escaped(name: &str) -> Cow<'_, str> {
    if KEYWORDS.contains(&name) {
        Cow::Owned(format!("%{name}"))
    } else {
        Cow::Borrowed(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_every_case_the_wire_uses_in_words() {
        for (name, expected) in [
            ("fiveHour", "five-hour"),
            ("InstanceQuota", "instance-quota"),
            ("instance_not_running", "instance-not-running"),
            ("claude-manager", "claude-manager"),
            ("image/png", "image-png"),
            ("zh-TW", "zh-tw"),
            ("x86_64", "x86-64"),
            ("avalancheM2Max", "avalanche-m2-max"),
            ("exitIP", "exit-ip"),
            ("MCPServer", "mcp-server"),
        ] {
            assert_eq!(kebab(name), expected);
            assert!(is_name(expected), "{expected}");
        }
    }

    #[test]
    fn tells_what_is_no_name() {
        for name in ["", "5-hour", "a--b", "-a", "a-", "Hour", "a_b"] {
            assert!(!is_name(name), "{name}");
        }
    }

    #[test]
    fn escapes_the_words_of_wit() {
        assert_eq!(escaped("list"), "%list");
        assert_eq!(escaped("from"), "%from");
        assert_eq!(escaped("list-files"), "list-files");
    }
}
