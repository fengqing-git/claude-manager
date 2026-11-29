//! A phone's message before it reaches the engine. Claude Code reads `@path` in a prompt as a
//! file to attach, without asking; a phone must not reach a file outside the conversation's
//! folder that way. So a mention that names an absolute or home path, climbs out with `..`, or
//! names a resource (`server:uri`, a drive, a URL) loses its meaning: a space goes after its
//! `@`, and the words stay for Claude to read. Mentions inside the folder are left as they are.

/// `text` with every mention that could reach outside the folder defused.
pub(crate) fn defuse_mentions(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    let mut previous: Option<char> = None;
    let mut rest = text;
    while let Some(character) = rest.chars().next() {
        let after = &rest[character.len_utf8()..];
        out.push(character);
        let starts_mention = character == '@' && previous.is_none_or(char::is_whitespace);
        if starts_mention && reaches_out(after) {
            out.push(' ');
        }
        previous = Some(character);
        rest = after;
    }
    out
}

/// Whether the mention that `target` begins (what follows its `@`) may name something outside
/// the folder.
fn reaches_out(target: &str) -> bool {
    let quoted = target.strip_prefix('"');
    let path: &str = match quoted {
        Some(inner) => inner.split('"').next().unwrap_or(inner),
        None => target.split(char::is_whitespace).next().unwrap_or(target),
    };
    if path.is_empty() {
        return false;
    }
    let is_rooted = path.starts_with(['/', '\\', '~']);
    let climbs = path
        .split(['/', '\\'])
        .any(|segment| segment == ".." || segment.starts_with("..."));
    let names_resource = path.contains(':');
    let hides = path.chars().any(|c| c.is_control() || c == '%');
    is_rooted || climbs || names_resource || hides
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mentions_outside_the_folder_lose_their_meaning() {
        for (sent, kept) in [
            ("look at @/etc/passwd", "look at @ /etc/passwd"),
            ("@~/.ssh/id_ed25519 please", "@ ~/.ssh/id_ed25519 please"),
            ("read @../secrets.txt", "read @ ../secrets.txt"),
            ("read @src/../../x", "read @ src/../../x"),
            ("@\"/Users/me/My Notes.md\"", "@ \"/Users/me/My Notes.md\""),
            ("@github:repo://x", "@ github:repo://x"),
            ("@C:\\Users\\me", "@ C:\\Users\\me"),
            ("@%2Fetc%2Fpasswd", "@ %2Fetc%2Fpasswd"),
            ("two\n@/a and\t@/b", "two\n@ /a and\t@ /b"),
        ] {
            assert_eq!(defuse_mentions(sent), kept, "{sent:?}");
        }
    }

    #[test]
    fn mentions_inside_the_folder_and_other_at_signs_stay() {
        for text in [
            "fix @src/main.rs and @README.md",
            "mail zoe@example.com",
            "@ alone",
            "@",
            "a@/b is not a mention",
            "配對 @docs/設計.md",
        ] {
            assert_eq!(defuse_mentions(text), text, "{text:?}");
        }
    }
}
