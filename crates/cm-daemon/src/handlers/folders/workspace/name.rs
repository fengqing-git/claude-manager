//! Folder names made from account names, which macOS, Windows and the way Linux reaches
//! Windows folders (`cm-guest-bridge`'s SFTP server) all accept.

/// Refused in names on Windows or macOS, besides control characters.
const REFUSED: &[char] = &['/', '\\', ':', '*', '?', '"', '<', '>', '|'];

/// Device names Windows reserves, whatever follows the first dot.
const DEVICES: &[&str] = &["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];

/// The folder name for the account called `name`, or `fallback` (its `claudeN` command)
/// when nothing of the name is left.
pub(super) fn folder_name(name: &str, fallback: &str) -> String {
    let replaced: String = name
        .chars()
        .map(|character| {
            if character.is_control() || REFUSED.contains(&character) {
                '_'
            } else {
                character
            }
        })
        .collect();
    // Windows drops trailing dots and spaces, and a leading dot hides the folder on the Mac.
    let trimmed =
        replaced.trim_matches(|character: char| character == '.' || character.is_whitespace());
    if trimmed.is_empty() {
        fallback.to_owned()
    } else if is_device(trimmed) {
        format!("_{trimmed}")
    } else {
        trimmed.to_owned()
    }
}

/// `name`, then `name 2`, `name 3`, …
pub(super) fn numbered(name: &str) -> impl Iterator<Item = String> + '_ {
    std::iter::once(name.to_owned()).chain((2u32..).map(move |number| format!("{name} {number}")))
}

fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let upper = stem.to_uppercase();
    if DEVICES.contains(&upper.as_str()) {
        return true;
    }
    let mut characters = upper.chars();
    let prefix: String = characters.by_ref().take(3).collect();
    matches!(prefix.as_str(), "COM" | "LPT")
        && matches!(
            (characters.next(), characters.next()),
            (Some('1'..='9' | '¹' | '²' | '³'), None)
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_names_stay_as_they_are() {
        for name in [
            "Work",
            "個人帳號",
            "my work 2",
            "Client A (old)",
            "naïve—café",
            "a.b",
        ] {
            assert_eq!(folder_name(name, "claude1"), name);
        }
    }

    #[test]
    fn characters_either_system_refuses_become_underscores() {
        assert_eq!(folder_name("a/b\\c:d", "claude1"), "a_b_c_d");
        assert_eq!(folder_name("what? *now*", "claude1"), "what_ _now_");
        assert_eq!(
            folder_name("\"quoted\" <x> | y", "claude1"),
            "_quoted_ _x_ _ y"
        );
    }

    #[test]
    fn leading_and_trailing_dots_and_spaces_go() {
        assert_eq!(folder_name("Work.", "claude1"), "Work");
        assert_eq!(folder_name(" Work .. ", "claude1"), "Work");
        assert_eq!(folder_name(".hidden", "claude1"), "hidden");
        assert_eq!(folder_name("..", "claude1"), "claude1");
        assert_eq!(folder_name(". . .", "claude3"), "claude3");
    }

    #[test]
    fn windows_device_names_get_a_prefix() {
        for name in [
            "CON", "con", "Nul", "aux.txt", "PRN .x", "COM1", "lpt9", "COM¹", "conin$",
        ] {
            assert_eq!(
                folder_name(name, "claude1"),
                format!("_{}", name.trim()),
                "{name}"
            );
        }
        for name in ["COM10", "COM0", "CONSOLE", "LPT", "nullable", "Con Edison"] {
            assert_eq!(folder_name(name, "claude1"), name, "{name}");
        }
    }

    #[test]
    fn numbers_follow_the_name() {
        let names: Vec<String> = numbered("Work").take(3).collect();
        assert_eq!(names, ["Work", "Work 2", "Work 3"]);
    }
}
