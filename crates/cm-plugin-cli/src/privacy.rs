//! What must not leave this computer inside what cm-plugin makes: the path of your home folder
//! and your user name, which a build could write into a file it makes.

use std::env;
use std::path::Path;

use crate::report::{Finding, Severity};

/// The texts to look for, with what each is.
pub fn needles() -> Vec<(&'static str, String)> {
    let mut needles = Vec::new();
    let home = env::var("HOME")
        .ok()
        .or_else(|| env::var("USERPROFILE").ok())
        .filter(|home| home.len() >= 4);
    if let Some(home) = &home {
        needles.push(("home", home.clone()));
        if home.contains('\\') {
            needles.push(("home", home.replace('\\', "/")));
        }
    }
    let user = env::var("USER")
        .ok()
        .or_else(|| env::var("USERNAME").ok())
        .or_else(|| {
            home.as_deref()
                .and_then(|home| Path::new(home).file_name())
                .map(|name| name.to_string_lossy().into_owned())
        });
    if let Some(user) = user.filter(|user| {
        user.len() >= 3
            && user
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-'))
    }) {
        needles.push(("user", user));
    }
    needles
}

/// Whether `needle` is in `bytes`.
pub fn contains(bytes: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && bytes.windows(needle.len()).any(|window| window == needle)
}

/// A warning for each kind of private text in the file at `path`.
pub fn scan(path: &str, bytes: &[u8]) -> Vec<Finding> {
    scan_for(&needles(), path, bytes)
}

/// One warning for the file when it holds a home folder or, failing that, a user name.
pub fn scan_for(needles: &[(&'static str, String)], path: &str, bytes: &[u8]) -> Vec<Finding> {
    for what in ["home", "user"] {
        let found = needles
            .iter()
            .any(|(kind, needle)| *kind == what && contains(bytes, needle.as_bytes()));
        if found {
            return vec![
                Finding::new("private_path", Severity::Warning)
                    .file(path.to_owned())
                    .arg("what", what),
            ];
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_home_folders_and_user_names() {
        let needles = vec![
            ("home", "/Users/someone".to_owned()),
            ("user", "someone".to_owned()),
        ];
        let found = scan_for(
            &needles,
            "plugin.wasm",
            b"panic at /Users/someone/.cargo/x.rs",
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].get("what"), Some("home"));
        let found = scan_for(&needles, "plugin.wasm", b"made by someone");
        assert_eq!(found[0].get("what"), Some("user"));
        assert!(scan_for(&needles, "plugin.wasm", b"/cm-plugin/registry/x.rs").is_empty());
        assert!(!contains(b"abc", b""));
    }
}
