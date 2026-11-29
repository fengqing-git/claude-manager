//! What the person pastes or drops into Claude Desktop: clipboard contents beyond plain text,
//! and files, either already in Linux (a shared folder, at the same path) or sent over.

use serde::{Deserialize, Serialize};

use crate::WireError;

/// Kinds of clipboard data the app hands to Linux.
pub const CLIPBOARD_MIMES: [&str; 2] = ["text/plain;charset=utf-8", "image/png"];
/// One clipboard offer's data in all, in bytes.
pub const MAX_CLIPBOARD_OFFER_BYTES: usize = 32 << 20;
/// An image Linux copies, in bytes.
pub const MAX_CLIPBOARD_IMAGE_BYTES: usize = 32 << 20;
/// Files in one paste or drop.
pub const MAX_TRANSFER_FILES: usize = 100;
/// One sent file, in bytes.
pub const MAX_FILE_BYTES: u64 = 2 << 30;
/// One chunk of a sent file, in bytes.
pub const MAX_FILE_CHUNK: usize = 4 << 20;
/// A sent file's name, in bytes.
pub const MAX_FILE_NAME_BYTES: usize = 255;
/// A shared folder path, in bytes.
pub const MAX_PATH_BYTES: usize = 4096;

/// One kind of data in a clipboard offer; its bytes follow in the payload, in order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardItem {
    pub mime: String,
    pub len: u32,
}

/// A file the person pastes or drops.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FileRef {
    /// In a shared folder: Linux sees it at this same absolute path.
    Shared { path: String },
    /// Sent over earlier in the stream with `file_begin` … `file_end`.
    Sent { transfer: u32 },
}

pub(crate) fn check_items(items: &[ClipboardItem], payload_len: usize) -> Result<(), WireError> {
    let invalid = |reason: &'static str| Err(WireError::Invalid(reason));
    if items.len() > CLIPBOARD_MIMES.len() {
        return invalid("too many clipboard items");
    }
    let mut total: u64 = 0;
    for (index, item) in items.iter().enumerate() {
        if !CLIPBOARD_MIMES.contains(&item.mime.as_str()) {
            return invalid("unsupported clipboard type");
        }
        if items[..index].iter().any(|seen| seen.mime == item.mime) {
            return invalid("repeated clipboard type");
        }
        total += u64::from(item.len);
    }
    if total > MAX_CLIPBOARD_OFFER_BYTES as u64 {
        return invalid("clipboard offer too large");
    }
    if total != payload_len as u64 {
        return invalid("clipboard payload length mismatch");
    }
    Ok(())
}

pub(crate) fn check_files(files: &[FileRef]) -> Result<(), WireError> {
    let invalid = |reason: &'static str| Err(WireError::Invalid(reason));
    if files.len() > MAX_TRANSFER_FILES {
        return invalid("too many files");
    }
    for file in files {
        if let FileRef::Shared { path } = file
            && !is_absolute_clean(path)
        {
            return invalid("shared file path not absolute and clean");
        }
    }
    Ok(())
}

/// A plain file name: no separators, not `.` or `..`, no control characters.
pub fn is_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_FILE_NAME_BYTES
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', '\0'])
        && !name.chars().any(char::is_control)
}

/// An absolute path without `.`/`..` segments, empty segments or control characters.
pub fn is_absolute_clean(path: &str) -> bool {
    path.len() <= MAX_PATH_BYTES
        && path.starts_with('/')
        && path.len() > 1
        && !path.chars().any(char::is_control)
        && path[1..]
            .split('/')
            .all(|segment| !segment.is_empty() && segment != "." && segment != "..")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_are_plain() {
        assert!(is_file_name("報告 v2.pdf"));
        assert!(!is_file_name("../etc/passwd"));
        assert!(!is_file_name("a/b"));
        assert!(!is_file_name(".."));
        assert!(!is_file_name("a\nb"));
        assert!(!is_file_name(""));
    }

    #[test]
    fn shared_paths_are_absolute_and_clean() {
        assert!(is_absolute_clean("/Users/me/專案/a.png"));
        assert!(!is_absolute_clean("relative/a.png"));
        assert!(!is_absolute_clean("/Users/me/../x"));
        assert!(!is_absolute_clean("/Users//me"));
        assert!(!is_absolute_clean("/"));
    }

    #[test]
    fn clipboard_items_match_their_payload() {
        let items = vec![
            ClipboardItem {
                mime: "image/png".into(),
                len: 10,
            },
            ClipboardItem {
                mime: "text/plain;charset=utf-8".into(),
                len: 5,
            },
        ];
        assert!(check_items(&items, 15).is_ok());
        assert!(check_items(&items, 14).is_err());
        let unknown = vec![ClipboardItem {
            mime: "application/x-sh".into(),
            len: 1,
        }];
        assert!(check_items(&unknown, 1).is_err());
    }
}
