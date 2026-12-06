//! Paths as the computer's list groups and names them (`projectPaths.ts`, `lib/paths.ts`): one
//! key per folder however it is spelled, and the names that tell two folders of one name apart.

use std::collections::HashMap;

/// `C:\…`, `C:/…` or `\\…`, which a `\\?\` path begins as (`isWindowsPath` of `lib/paths.ts`).
fn is_windows_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    let is_drive = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    is_drive || path.starts_with(r"\\")
}

/// A Windows path without the `\\?\` of a canonical one; any other path as it is.
pub fn plain_path(path: &str) -> String {
    if let Some(rest) = path.get(..8)
        && rest.eq_ignore_ascii_case(r"\\?\UNC\")
    {
        return format!(r"\\{}", &path[8..]);
    }
    match path.strip_prefix(r"\\?\") {
        Some(rest) if is_drive_start(rest) => rest.to_owned(),
        _ => path.to_owned(),
    }
}

fn is_drive_start(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
}

/// The one key of a folder: Windows paths plain, with `\`, in lower case; others without the
/// slashes they end with.
pub fn project_key(path: &str) -> String {
    if !is_windows_path(path) {
        return if path.len() > 1 {
            path.trim_end_matches('/').to_owned()
        } else {
            path.to_owned()
        };
    }
    let key = plain_path(path).replace('/', "\\").to_lowercase();
    if is_drive_root(&key) {
        key
    } else {
        key.trim_end_matches('\\').to_owned()
    }
}

/// `c:\`, a drive's own root.
fn is_drive_root(key: &str) -> bool {
    let bytes = key.as_bytes();
    bytes.len() == 3 && bytes[0].is_ascii_lowercase() && bytes[1] == b':' && bytes[2] == b'\\'
}

/// `C:\` of a drive path, `\\?\` prefix and all; nothing for any other.
fn windows_root(path: &str) -> &str {
    let offset = if path.starts_with(r"\\?\") { 4 } else { 0 };
    let bytes = path.as_bytes();
    let is_root = bytes.len() >= offset + 3
        && bytes[offset].is_ascii_alphabetic()
        && bytes[offset + 1] == b':'
        && bytes[offset + 2] == b'\\';
    if is_root { &path[..offset + 3] } else { "" }
}

fn trim_separators(path: &str) -> &str {
    if !is_windows_path(path) {
        return path.trim_end_matches('/');
    }
    let root = windows_root(path);
    let trimmed = path.trim_end_matches(['\\', '/']);
    if trimmed.len() < root.len() {
        root
    } else {
        trimmed
    }
}

/// The last part of a path, such as `app` for `/Users/me/Developer/app` or `C:\Dev\app`.
pub fn base_name(path: &str) -> String {
    let trimmed = trim_separators(path);
    if is_windows_path(trimmed) && trimmed == windows_root(trimmed) {
        return trimmed.to_owned();
    }
    let separator = if is_windows_path(trimmed) {
        trimmed.rfind(['\\', '/'])
    } else {
        trimmed.rfind('/')
    };
    match separator {
        None => trimmed.to_owned(),
        Some(index) if index + 1 == trimmed.len() => "/".to_owned(),
        Some(index) => trimmed[index + 1..].to_owned(),
    }
}

/// The folders of `path`, outermost first.
fn parts_of(path: &str) -> Vec<String> {
    let plain = plain_path(path);
    let parts: Vec<&str> = if is_windows_path(&plain) {
        plain.split(['\\', '/']).collect()
    } else {
        plain.split('/').collect()
    };
    parts
        .into_iter()
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

/// A folder's own name, and the parent folders that tell it apart from another of the same
/// name (`Work` for `~/Work/app` beside `~/Personal/app`), outermost first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectName {
    pub name: String,
    pub hint: Option<String>,
}

/// Each path's name; paths whose names are the same regardless of case also get the shortest run
/// of parent folders that makes each different, as an editor's tabs do.
pub fn project_names(paths: &[&str]) -> HashMap<String, ProjectName> {
    let mut names: HashMap<String, ProjectName> = HashMap::new();
    let mut by_name: Vec<(String, Vec<&str>)> = Vec::new();
    for path in paths {
        let name = base_name(&plain_path(path));
        let folded = name.to_lowercase();
        match by_name.iter_mut().find(|(known, _)| *known == folded) {
            Some((_, same)) => same.push(path),
            None => by_name.push((folded, vec![path])),
        }
        names.insert((*path).to_owned(), ProjectName { name, hint: None });
    }
    for (_, same) in by_name {
        if same.len() < 2 {
            continue;
        }
        let parents: Vec<Vec<String>> = same
            .iter()
            .map(|path| {
                let mut parts = parts_of(path);
                parts.pop();
                parts.reverse();
                parts
            })
            .collect();
        for (index, path) in same.iter().enumerate() {
            let own = &parents[index];
            let mut depth = 1;
            while depth < own.len()
                && parents
                    .iter()
                    .enumerate()
                    .any(|(at, other)| at != index && prefix(other, depth) == prefix(own, depth))
            {
                depth += 1;
            }
            let mut hint: Vec<&str> = own.iter().take(depth).map(String::as_str).collect();
            hint.reverse();
            let hint = hint.join("/");
            if let Some(known) = names.get_mut(*path) {
                known.hint = (!hint.is_empty()).then_some(hint);
            }
        }
    }
    names
}

fn prefix(parts: &[String], depth: usize) -> String {
    parts
        .iter()
        .take(depth)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("/")
}

/// A Windows path as its spellings compare.
fn windows_key(path: &str) -> String {
    let plain = plain_path(path);
    let is_share = plain.starts_with(['\\', '/'])
        && plain
            .chars()
            .nth(1)
            .is_some_and(|second| matches!(second, '\\' | '/'));
    let body = if is_share { &plain[2..] } else { &plain[..] };
    let mut parts = String::new();
    let mut was_separator = false;
    for character in body.chars() {
        if matches!(character, '\\' | '/') {
            if !was_separator {
                parts.push('\\');
            }
            was_separator = true;
        } else {
            parts.push(character);
            was_separator = false;
        }
    }
    let key = format!("{}{parts}", if is_share { r"\\" } else { "" }).to_lowercase();
    if is_drive_root(&key) {
        key
    } else {
        key.trim_end_matches('\\').to_owned()
    }
}

/// Whether `path` is `folder` or inside it; a path that climbs with `..` never is.
pub fn is_within(path: &str, folder: &str) -> bool {
    if is_windows_path(folder) {
        if !is_windows_path(path) || path.split(['\\', '/']).any(|part| part == "..") {
            return false;
        }
        let base = windows_key(folder);
        let candidate = windows_key(path);
        let inside = if base.ends_with('\\') {
            base.clone()
        } else {
            format!("{base}\\")
        };
        return candidate == base || candidate.starts_with(&inside);
    }
    if path.split('/').any(|part| part == "..") {
        return false;
    }
    let base = folder.trim_end_matches('/');
    path == base || path.starts_with(&format!("{base}/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_has_one_key_however_it_is_spelled() {
        assert_eq!(project_key("/Users/me/app/"), "/Users/me/app");
        assert_eq!(project_key("/"), "/");
        assert_eq!(project_key(r"\\?\C:\Dev\App\"), r"c:\dev\app");
        assert_eq!(project_key("C:/Dev/App"), r"c:\dev\app");
        assert_eq!(project_key(r"C:\"), r"c:\");
    }

    #[test]
    fn names_are_the_last_part() {
        assert_eq!(base_name("/Users/me/Developer/app"), "app");
        assert_eq!(base_name("/Users/me/Developer/app/"), "app");
        assert_eq!(base_name(r"C:\Dev\site"), "site");
        assert_eq!(base_name(r"C:\"), r"C:\");
        assert_eq!(base_name("app"), "app");
    }

    #[test]
    fn folders_of_one_name_are_told_apart_by_their_parents() {
        let names = project_names(&[
            "/Users/me/Work/app",
            "/Users/me/Personal/app",
            "/Users/me/Work/client/site",
            "/Users/me/Old/client/site",
            "/Users/me/tool",
        ]);
        let hint = |path: &str| names[path].hint.clone();
        assert_eq!(hint("/Users/me/Work/app").as_deref(), Some("Work"));
        assert_eq!(hint("/Users/me/Personal/app").as_deref(), Some("Personal"));
        assert_eq!(
            hint("/Users/me/Work/client/site").as_deref(),
            Some("Work/client")
        );
        assert_eq!(hint("/Users/me/tool"), None);
        assert_eq!(names["/Users/me/tool"].name, "tool");
    }

    #[test]
    fn inside_is_inside_and_climbing_out_never_is() {
        assert!(is_within("/a/b/c", "/a/b"));
        assert!(is_within("/a/b", "/a/b/"));
        assert!(!is_within("/a/bc", "/a/b"));
        assert!(!is_within("/a/b/../x", "/a/b"));
        assert!(is_within(r"c:\A\b", r"C:\a"));
        assert!(is_within(r"\\?\C:\a\b", r"C:\a"));
    }
}
