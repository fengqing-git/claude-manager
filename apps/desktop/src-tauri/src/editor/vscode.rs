//! `vscode://file/<path>[:<line>]` links, the form VS Code documents for opening a file at a
//! line from another app.
//!
//! VS Code percent-decodes the whole path of the link, then reads a trailing `:<line>` off the
//! decoded path (`parseLineAndColumnAware`, with `gotoLineMode` on for protocol links). The
//! separator therefore stays a plain `:`, as in VS Code's documentation, and every byte outside
//! the unreserved set is encoded: a bare `#` or `?` would end the path, a bare `%` would be
//! decoded as an escape. Windows paths become `C:/…`, which VS Code reads as a drive. Because
//! the decoding comes first, VS Code still reads a name that itself ends in `:<digits>` as a
//! line, however it is encoded.

use std::ffi::OsStr;
use std::fmt::Write as _;
use std::path::Path;

const PREFIX: &str = "vscode://file";
/// VS Code opens these as a workspace, whose settings and folders can point anywhere.
const WORKSPACE_EXTENSION: &str = "code-workspace";

/// The link that opens `path` (an absolute path whose links are resolved) in VS Code, or `None`
/// when it has no such form, for example a path that is not UTF-8.
pub(super) fn file_url(path: &Path, line: Option<u32>) -> Option<String> {
    let text = path.to_str()?;
    #[cfg(windows)]
    let mut url = windows_url(text)?;
    #[cfg(not(windows))]
    let mut url = unix_url(text)?;
    if let Some(line) = line {
        let _ = write!(url, ":{line}");
    }
    Some(url)
}

/// Whether VS Code would open `path` as a workspace rather than as a file.
pub(super) fn opens_as_workspace(path: &Path) -> bool {
    path.extension()
        .and_then(OsStr::to_str)
        .is_some_and(|extension| extension.eq_ignore_ascii_case(WORKSPACE_EXTENSION))
}

#[cfg(any(not(windows), test))]
fn unix_url(path: &str) -> Option<String> {
    let rest = path.strip_prefix('/')?;
    let mut url = String::from(PREFIX);
    for component in rest.split('/') {
        url.push('/');
        encode(component, &mut url);
    }
    Some(url)
}

#[cfg(any(windows, test))]
fn windows_url(path: &str) -> Option<String> {
    let [drive, b':', b'\\', ..] = path.as_bytes() else {
        return None;
    };
    if !drive.is_ascii_alphabetic() {
        return None;
    }
    let mut url = format!("{PREFIX}/{}:", char::from(*drive));
    for component in path[3..].split('\\') {
        url.push('/');
        encode(component, &mut url);
    }
    Some(url)
}

/// RFC 3986 percent-encoding of everything but unreserved characters, byte by byte (UTF-8).
fn encode(component: &str, url: &mut String) {
    for byte in component.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            url.push(char::from(byte));
        } else {
            let _ = write!(url, "%{byte:02X}");
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn mac_paths_keep_their_slashes_and_encode_the_rest() {
        assert_eq!(
            unix_url("/Users/me/my project/src/main.rs").as_deref(),
            Some("vscode://file/Users/me/my%20project/src/main.rs")
        );
        assert_eq!(
            unix_url("/Users/me/文件/筆記.md").as_deref(),
            Some("vscode://file/Users/me/%E6%96%87%E4%BB%B6/%E7%AD%86%E8%A8%98.md")
        );
        assert_eq!(
            unix_url("/w/#1 ?q=a&b%20c:d").as_deref(),
            Some("vscode://file/w/%231%20%3Fq%3Da%26b%2520c%3Ad")
        );
        assert_eq!(
            unix_url("/w/a-b_c.d~e").as_deref(),
            Some("vscode://file/w/a-b_c.d~e")
        );
        assert_eq!(unix_url("relative/path"), None);
    }

    #[test]
    fn windows_paths_become_drive_links() {
        assert_eq!(
            windows_url(r"C:\Users\Me\my project\a#b.txt").as_deref(),
            Some("vscode://file/C:/Users/Me/my%20project/a%23b.txt")
        );
        assert_eq!(
            windows_url(r"d:\工作\筆記.md").as_deref(),
            Some("vscode://file/d:/%E5%B7%A5%E4%BD%9C/%E7%AD%86%E8%A8%98.md")
        );
        for path in [
            r"\\server\share\a.txt",
            r"\\?\C:\a.txt",
            r"C:a.txt",
            r"1:\a.txt",
            "/Users/me/a.txt",
        ] {
            assert_eq!(windows_url(path), None, "{path}");
        }
    }

    #[test]
    fn the_line_follows_an_unencoded_colon() {
        #[cfg(not(windows))]
        let (path, base) = ("/Users/me/a b.rs", "vscode://file/Users/me/a%20b.rs");
        #[cfg(windows)]
        let (path, base) = (r"C:\Users\me\a b.rs", "vscode://file/C:/Users/me/a%20b.rs");
        assert_eq!(file_url(Path::new(path), None).as_deref(), Some(base));
        assert_eq!(
            file_url(Path::new(path), Some(42)).as_deref(),
            Some(format!("{base}:42").as_str())
        );
        // A colon in a name is encoded; only the separator is bare.
        let named = file_url(Path::new(&format!("{path}:7")), Some(3)).unwrap();
        assert!(named.ends_with("%3A7:3"), "{named}");
    }

    #[test]
    fn workspace_files_are_recognised_in_any_case() {
        for path in ["/w/team.code-workspace", "/w/TEAM.Code-Workspace"] {
            assert!(opens_as_workspace(Path::new(path)), "{path}");
        }
        for path in [
            "/w/code-workspace",
            "/w/.code-workspace",
            "/w/a.json",
            "/w/a.code-workspace.txt",
        ] {
            assert!(!opens_as_workspace(Path::new(path)), "{path}");
        }
    }
}
