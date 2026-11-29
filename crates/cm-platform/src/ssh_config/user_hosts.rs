//! The hosts the user's own SSH settings name, read the way `ssh` reads a `Host` line.

/// Whether `contents` has a `Host` line that names `alias` itself. Patterns with wildcards
/// and negated names do not count. Case is ignored, as `ssh` lowercases both sides.
pub(super) fn names_host(contents: &[u8], alias: &str) -> bool {
    let contents = contents.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(contents);
    contents
        .split(|&byte| byte == b'\n')
        .filter_map(|line| host_patterns(&String::from_utf8_lossy(line)))
        .flatten()
        .any(|pattern| pattern.eq_ignore_ascii_case(alias))
}

/// The patterns of a `Host` line; `None` for any other line.
fn host_patterns(line: &str) -> Option<Vec<String>> {
    let line = line.trim_matches([' ', '\t', '\r', '\x0c']);
    let (keyword, rest) = match line.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"')?,
        None => {
            let end = line.find([' ', '\t', '"', '=']).unwrap_or(line.len());
            line.split_at(end)
        }
    };
    if !keyword.eq_ignore_ascii_case("host") {
        return None;
    }
    let rest = rest.trim_start_matches([' ', '\t']);
    let rest = rest
        .strip_prefix('=')
        .map_or(rest, |rest| rest.trim_start_matches([' ', '\t']));
    Some(arguments(rest))
}

/// Splits what follows a keyword as `ssh` does: at blanks outside quotes, with `\` keeping a
/// quote, a backslash or a blank, and `#` starting a comment where an argument would start.
fn arguments(text: &str) -> Vec<String> {
    let mut arguments = Vec::new();
    let mut characters = text.chars().peekable();
    loop {
        while characters
            .next_if(|&next| next == ' ' || next == '\t')
            .is_some()
        {}
        if matches!(characters.peek(), None | Some('#')) {
            return arguments;
        }
        let mut argument = String::new();
        let mut quote = None;
        while let Some(character) = characters.next() {
            match character {
                '\\' => {
                    let escaped = characters.next_if(|&next| {
                        matches!(next, '\'' | '"' | '\\') || (quote.is_none() && next == ' ')
                    });
                    argument.push(escaped.unwrap_or('\\'));
                }
                ' ' | '\t' if quote.is_none() => break,
                '"' | '\'' if quote.is_none() => quote = Some(character),
                _ if quote == Some(character) => quote = None,
                _ => argument.push(character),
            }
        }
        arguments.push(argument);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_name_however_the_host_line_is_written() {
        for config in [
            "Host claude1\n",
            "host claude1",
            "  HOST\tclaude1  \r\n",
            "Host=claude1\n",
            "Host = claude1\n",
            "Host \"claude1\"\n",
            "Host 'claude1'\n",
            "\"Host\" claude1\n",
            "Host work claude1 other\n",
            "Host work\n  User me\n\nHost Claude1\n  User you\n",
            "Host claude1 # mine\n",
            "\u{feff}Host claude1\n",
            "Match all\nHost claude1\n",
        ] {
            assert!(names_host(config.as_bytes(), "claude1"), "{config:?}");
        }
    }

    #[test]
    fn other_names_patterns_and_keywords_do_not_count() {
        for config in [
            "",
            "Host claude10\n",
            "Host claude\n",
            "Host xclaude1\n",
            "Host claude?\n",
            "Host claude*\n",
            "Host *\n",
            "Host !claude1\n",
            "Host work # claude1\n",
            "# Host claude1\n",
            "HostName claude1\n",
            "HostKeyAlias claude1\n",
            "Match host claude1\n",
            "Host \"claude1 work\"\n",
            "Host cl\\aude1\n",
            "Hostclaude1\n",
            "User claude1\n",
            "Include claude1\n",
        ] {
            assert!(!names_host(config.as_bytes(), "claude1"), "{config:?}");
        }
    }

    #[test]
    fn splits_arguments_like_ssh() {
        assert_eq!(arguments("a  b\tc"), ["a", "b", "c"]);
        assert_eq!(arguments("\"a b\" 'c d' e\\ f"), ["a b", "c d", "e f"]);
        assert_eq!(
            arguments("a\\\"b \"c\\\"d\" x\\y"),
            ["a\"b", "c\"d", "x\\y"]
        );
        assert_eq!(arguments("a#b #c d"), ["a#b"]);
        assert_eq!(arguments("\"unclosed quote"), ["unclosed quote"]);
        assert!(arguments("   ").is_empty());
    }
}
