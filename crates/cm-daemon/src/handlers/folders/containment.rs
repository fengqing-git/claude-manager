//! Whether one shared folder's path lies inside another's, by the rules of this computer's
//! paths. Paths are canonical, spelled as the system resolved them, so names compare exactly.

/// Whether `path` lies strictly inside `folder`.
pub(crate) fn is_inside(path: &str, folder: &str) -> bool {
    if cfg!(windows) {
        is_inside_windows(path, folder)
    } else {
        is_inside_unix(path, folder)
    }
}

fn is_inside_unix(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// Either separator may be used, and the drive letter's case and the `\\?\` that Windows
/// puts before the paths it resolves don't matter. A path Windows could resolve somewhere
/// else, as with `..` or a drive-relative `C:x`, is never inside anything.
fn is_inside_windows(path: &str, folder: &str) -> bool {
    let (Some(path), Some(folder)) = (WindowsPath::parse(path), WindowsPath::parse(folder)) else {
        return false;
    };
    path.root == folder.root
        && path.names.len() > folder.names.len()
        && path
            .names
            .iter()
            .zip(&folder.names)
            .all(|(name, wanted)| name == wanted)
}

struct WindowsPath<'a> {
    root: Root<'a>,
    names: Vec<&'a str>,
}

enum Root<'a> {
    /// The drive letter, in upper case.
    Drive(u8),
    /// `\\server\share`.
    Share { server: &'a str, share: &'a str },
}

impl PartialEq for Root<'_> {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Drive(first), Self::Drive(second)) => first == second,
            // Server and share names ignore case.
            (
                Self::Share { server, share },
                Self::Share {
                    server: other_server,
                    share: other_share,
                },
            ) => {
                server.eq_ignore_ascii_case(other_server) && share.eq_ignore_ascii_case(other_share)
            }
            _ => false,
        }
    }
}

impl<'a> WindowsPath<'a> {
    /// `C:\…`, `\\server\share\…`, or either after `\\?\` (`\\?\UNC\` for a share). Other
    /// device paths, such as `\\.\…` or `\\?\Volume{…}\…`, are refused.
    fn parse(text: &'a str) -> Option<Self> {
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return match rest.strip_prefix(r"UNC\") {
                Some(share) => Self::share(share),
                None => Self::drive(rest),
            };
        }
        match text.as_bytes() {
            [first, second, ..] if is_separator(*first) && is_separator(*second) => {
                let rest = &text[2..];
                if rest.starts_with(['?', '.']) {
                    None
                } else {
                    Self::share(rest)
                }
            }
            _ => Self::drive(text),
        }
    }

    fn drive(text: &'a str) -> Option<Self> {
        match text.as_bytes() {
            [letter, b':', separator, ..]
                if letter.is_ascii_alphabetic() && is_separator(*separator) =>
            {
                Some(Self {
                    root: Root::Drive(letter.to_ascii_uppercase()),
                    names: names(&text[3..])?,
                })
            }
            _ => None,
        }
    }

    fn share(text: &'a str) -> Option<Self> {
        let names = names(text)?;
        let [server, share, ..] = names[..] else {
            return None;
        };
        Some(Self {
            root: Root::Share { server, share },
            names: names[2..].to_vec(),
        })
    }
}

fn is_separator(byte: u8) -> bool {
    byte == b'\\' || byte == b'/'
}

/// The names below a root, refusing empty ones and those of only dots and spaces, which
/// Windows trims or reads as `.` and `..`.
fn names(text: &str) -> Option<Vec<&str>> {
    if text.is_empty() {
        return Some(Vec::new());
    }
    text.split(['\\', '/'])
        .map(|name| (!name.trim_end_matches(['.', ' ']).is_empty()).then_some(name))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unix_containment_respects_path_boundaries() {
        assert!(is_inside_unix("/Users/a/project/src", "/Users/a/project"));
        assert!(!is_inside_unix("/Users/a/project", "/Users/a/project"));
        assert!(!is_inside_unix("/Users/a/project2", "/Users/a/project"));
        assert!(!is_inside_unix("/Users/a", "/Users/a/project"));
        // A backslash is part of a name on the Mac.
        assert!(!is_inside_unix(r"/Users/a/project\src", "/Users/a/project"));
    }

    #[test]
    fn windows_subfolders_are_inside_however_the_start_is_spelled() {
        let repo = r"\\?\C:\Users\user1\repo";
        for path in [
            r"\\?\C:\Users\user1\repo\.claude\worktrees\cm-check",
            r"C:\Users\user1\repo\.claude\worktrees\cm-check",
            r"\\?\c:\Users\user1\repo\src",
            "C:/Users/user1/repo/src",
            r"C:\Users\user1\repo/src\app",
        ] {
            assert!(is_inside_windows(path, repo), "{path}");
        }
        assert!(is_inside_windows(
            r"\\?\C:\Users\user1\repo\src",
            r"c:\Users\user1\repo"
        ));
        assert!(is_inside_windows(r"\\?\D:\data", r"\\?\D:\"));
        let share = r"\\server\share\repo";
        for path in [
            r"\\?\UNC\server\share\repo\src",
            r"\\SERVER\Share\repo\src",
            "//server/share/repo/src",
        ] {
            assert!(is_inside_windows(path, share), "{path}");
        }
        assert!(is_inside_windows(
            r"\\server\share\repo\src",
            r"\\?\UNC\server\share\repo"
        ));
    }

    #[test]
    fn windows_paths_outside_or_not_plain_are_never_inside() {
        let repo = r"\\?\C:\Users\user1\repo";
        for path in [
            repo,
            r"C:\Users\user1\repo",
            r"\\?\C:\Users\user1\repo2",
            r"\\?\C:\Users\user1\repo2\src",
            r"\\?\C:\Users\user1",
            r"\\?\D:\Users\user1\repo\src",
            r"\\?\C:\Users\user1\Repo\src",
            r"\\?\C:\Users\user1\repo\..\secret",
            r"\\?\C:\Users\user1\repo\src\..\..\secret",
            r"C:\Users\user1\repo\..",
            r"C:\Users\user1\repo\. \x",
            r"C:\Users\user1\repo\.. \x",
            r"C:\Users\user1\repo\...\x",
            r"C:\Users\user1\repo\\src",
            r"C:\Users\user1\repo\src\",
            r"C:Users\user1\repo\src",
            r"\Users\user1\repo\src",
            "/Users/user1/repo/src",
            r"\\.\C:\Users\user1\repo\src",
            r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\Users\user1\repo\src",
            r"\\?\UNC\server\share\Users\user1\repo\src",
            r"Users\user1\repo\src",
            "",
        ] {
            assert!(!is_inside_windows(path, repo), "{path}");
        }
        for folder in [
            r"\\?\C:\Users\user1\repo\",
            r"\\?\C:\Users\user1\repo\.",
            r"\\?\C:\Users\user1\repo\src\..",
            r"C:Users\user1\repo",
            r"\\.\C:\Users\user1\repo",
            "",
        ] {
            assert!(
                !is_inside_windows(r"\\?\C:\Users\user1\repo\src", folder),
                "{folder}"
            );
        }
        let share = r"\\server\share\repo";
        for path in [
            r"\\server\other\repo\src",
            r"\\other\share\repo\src",
            r"\\server\share\repo2\src",
            r"\\server\share",
            r"\\server",
            r"\\?\UNC\server",
            r"\\?\unc\server\share\repo\src",
            r"C:\repo\src",
        ] {
            assert!(!is_inside_windows(path, share), "{path}");
        }
    }
}
