//! A new folder the person names in the picker: a plain name that both macOS and Windows
//! accept, made inside a folder that exists, never over something already there.

use std::path::PathBuf;

use cm_proto::{ApiError, ErrorCode};

use super::{folder_error, resolve_folder};

const MAX_NAME_BYTES: usize = 255;
const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Whether `name` makes a folder on both systems: no separators or characters Windows
/// refuses, no trailing dot or space, not a device name, not `.` or `..`.
pub(super) fn is_folder_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default();
    !name.trim().is_empty()
        && name.len() <= MAX_NAME_BYTES
        && name != "."
        && name != ".."
        && !name.ends_with(['.', ' '])
        && !name.starts_with(' ')
        && !name.chars().any(|c| {
            c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
        && !RESERVED
            .iter()
            .any(|reserved| reserved.eq_ignore_ascii_case(stem))
}

/// Makes `name` inside `parent`; blocking. Returns the new folder, links resolved.
pub(super) fn make_folder(parent: &str, name: &str) -> Result<PathBuf, ApiError> {
    if !is_folder_name(name) {
        return Err(ApiError::new(
            ErrorCode::FileNameInvalid,
            "not a name a folder can have",
        ));
    }
    let parent = resolve_folder(parent)?;
    let folder = parent.join(name);
    match std::fs::create_dir(&folder) {
        Ok(()) => std::fs::canonicalize(&folder).map_err(|error| folder_error(&error)),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Err(ApiError::new(
            ErrorCode::NameTaken,
            "something with that name is already there",
        )),
        Err(error) => Err(folder_error(&error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_names_both_systems_take() {
        for name in ["專案", "my app", "v2.0", ".config", "a-b_c"] {
            assert!(is_folder_name(name), "{name}");
        }
        for name in [
            "",
            " ",
            ".",
            "..",
            "a/b",
            r"a\b",
            "a:b",
            "what?",
            "trailing.",
            "trailing ",
            " leading",
            "CON",
            "nul.txt",
            "Com1",
            "tab\there",
        ] {
            assert!(!is_folder_name(name), "{name:?}");
        }
        assert!(!is_folder_name(&"x".repeat(MAX_NAME_BYTES + 1)));
    }

    #[test]
    fn makes_a_folder_but_never_over_another() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().to_str().unwrap();
        let made = make_folder(parent, "新資料夾").unwrap();
        assert!(made.is_dir());
        assert_eq!(made.file_name().unwrap(), "新資料夾");
        assert_eq!(
            make_folder(parent, "新資料夾").unwrap_err().code,
            ErrorCode::NameTaken
        );
        assert_eq!(
            make_folder(parent, "../escape").unwrap_err().code,
            ErrorCode::FileNameInvalid
        );
        assert_eq!(
            make_folder(root.path().join("gone").to_str().unwrap(), "a")
                .unwrap_err()
                .code,
            ErrorCode::FolderMissing
        );
    }
}
