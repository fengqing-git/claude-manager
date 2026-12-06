//! The one path a phone is given (`list.path`), with this computer's home folder as `~`, however
//! the path spells it: a Windows path in another case, with `/` or with a `\\?\` prefix.

use std::path::Path;

use cm_remote::api::list_rules::plain_path;

/// A project's path or a conversation's, as a phone may copy it: the home folder as `~`.
pub(super) fn shown_path(path: &str, home: &Path) -> String {
    let path = plain_path(path);
    let home = plain_path(&home.to_string_lossy());
    let shown = match under_home(&path, &home) {
        Some(rest) => format!("~{rest}"),
        None => path,
    };
    cm_remote::fit_text(&shown, cm_proto::MAX_PROJECT_PATH)
}

/// `C:…` or `\\…`: compared without case, either slash a separator.
fn is_windows(path: &str) -> bool {
    path.as_bytes().get(1) == Some(&b':') || path.starts_with(r"\\")
}

/// What follows `home` in `path`, from its separator on; empty for the home folder itself, none
/// when `path` is not in it. A home of nothing but separators holds nothing.
fn under_home<'a>(path: &'a str, home: &str) -> Option<&'a str> {
    let windows = is_windows(home);
    let separators: &[char] = if windows { &['/', '\\'] } else { &['/'] };
    let home = home.trim_end_matches(separators);
    if home.is_empty() {
        return None;
    }
    let head = path.get(..home.len())?;
    let is_home = if windows {
        head.bytes().zip(home.bytes()).all(|(one, other)| {
            one.eq_ignore_ascii_case(&other)
                || (matches!(one, b'/' | b'\\') && matches!(other, b'/' | b'\\'))
        })
    } else {
        head == home
    };
    let rest = &path[home.len()..];
    (is_home && (rest.is_empty() || rest.starts_with(separators))).then_some(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(path: &str, home: &str) -> String {
        shown_path(path, Path::new(home))
    }

    #[test]
    fn the_home_folder_is_a_tilde_and_its_neighbours_are_not() {
        assert_eq!(shown("/Users/ana/app", "/Users/ana"), "~/app");
        assert_eq!(shown("/Users/ana", "/Users/ana"), "~");
        assert_eq!(shown("/Users/ana2/app", "/Users/ana"), "/Users/ana2/app");
        assert_eq!(shown("/home/ana/app", "/home/ana"), "~/app");
        assert_eq!(shown("/Users/Ana/app", "/Users/ana"), "/Users/Ana/app");
        assert_eq!(
            shown("/Volumes/Data/app", "/Users/ana"),
            "/Volumes/Data/app"
        );
    }

    #[test]
    fn a_home_written_with_a_trailing_slash_is_the_same_home() {
        assert_eq!(shown("/Users/ana/app", "/Users/ana/"), "~/app");
        assert_eq!(shown("/Users/ana/app", "/"), "/Users/ana/app");
        assert_eq!(shown("/Users/ana/app", ""), "/Users/ana/app");
    }

    #[test]
    fn a_windows_home_is_found_in_any_case_and_spelling() {
        let home = r"C:\Users\Ana";
        assert_eq!(shown(r"C:\Users\Ana\app", home), r"~\app");
        assert_eq!(shown(r"c:\users\ana\app", home), r"~\app");
        assert_eq!(shown(r"\\?\C:\Users\Ana\app", home), r"~\app");
        assert_eq!(shown("C:/Users/Ana/app", home), "~/app");
        assert_eq!(shown(r"C:\Users\Ana2\app", home), r"C:\Users\Ana2\app");
        assert_eq!(shown(r"D:\Users\Ana\app", home), r"D:\Users\Ana\app");
    }
}
