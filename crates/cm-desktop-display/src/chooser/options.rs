//! The options of a file chooser call, read defensively: a value of the wrong type counts as
//! absent, text is clamped to what the wire carries, and a folder must be absolute and clean.

use cm_desktop_wire::{MAX_LABEL_CHARS, MAX_TITLE_CHARS, is_absolute_clean};

/// An option's value, reduced to the types the folder chooser reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OptionValue {
    Text(String),
    Flag(bool),
    Bytes(Vec<u8>),
    /// Missing, or of a type no option here has.
    Other,
}

/// What a folder chooser asks of this computer's picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FolderRequest {
    pub title: String,
    pub accept_label: Option<String>,
    pub multiple: bool,
    pub current_folder: Option<String>,
}

/// Whether the call asks for folders rather than files.
pub(crate) fn is_directory(option: impl Fn(&str) -> OptionValue) -> bool {
    option("directory") == OptionValue::Flag(true)
}

pub(crate) fn folder_request(title: &str, option: impl Fn(&str) -> OptionValue) -> FolderRequest {
    let accept_label = match option("accept_label") {
        OptionValue::Text(label) => Some(clamp(&without_mnemonics(&label), MAX_LABEL_CHARS))
            .filter(|label| !label.trim().is_empty()),
        _ => None,
    };
    let current_folder = match option("current_folder") {
        OptionValue::Bytes(bytes) => clean_folder(&bytes),
        _ => None,
    };
    FolderRequest {
        title: clamp(title, MAX_TITLE_CHARS),
        accept_label,
        multiple: option("multiple") == OptionValue::Flag(true),
        current_folder,
    }
}

fn clamp(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

/// The label as GTK shows it: `_` marks the next letter as the button's shortcut and `__` is
/// an underscore.
fn without_mnemonics(label: &str) -> String {
    let mut shown = String::with_capacity(label.len());
    let mut chars = label.chars();
    while let Some(c) = chars.next() {
        if c != '_' {
            shown.push(c);
        } else if let Some(next) = chars.next() {
            shown.push(next);
        }
    }
    shown
}

/// A byte string path (GLib adds a trailing NUL) that is valid UTF-8, absolute and clean; a
/// single trailing slash is dropped.
fn clean_folder(bytes: &[u8]) -> Option<String> {
    let end = bytes
        .iter()
        .rposition(|byte| *byte != 0)
        .map_or(0, |last| last + 1);
    let path = std::str::from_utf8(&bytes[..end]).ok()?;
    let path = match path.strip_suffix('/') {
        Some(trimmed) if !trimmed.is_empty() => trimmed,
        _ => path,
    };
    is_absolute_clean(path).then(|| path.to_owned())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn options(pairs: &[(&str, OptionValue)]) -> impl Fn(&str) -> OptionValue {
        let map: HashMap<String, OptionValue> = pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect();
        move |key| map.get(key).cloned().unwrap_or(OptionValue::Other)
    }

    #[test]
    fn only_a_true_directory_flag_asks_for_folders() {
        assert!(is_directory(options(&[(
            "directory",
            OptionValue::Flag(true)
        )])));
        assert!(!is_directory(options(&[(
            "directory",
            OptionValue::Flag(false)
        )])));
        assert!(!is_directory(options(&[(
            "directory",
            OptionValue::Text("true".into())
        )])));
        assert!(!is_directory(options(&[])));
    }

    #[test]
    fn reads_the_folder_options_it_knows() {
        let request = folder_request(
            "Choose a folder",
            options(&[
                ("accept_label", OptionValue::Text("_Select".into())),
                ("multiple", OptionValue::Flag(true)),
                (
                    "current_folder",
                    OptionValue::Bytes(b"/home/ann/\0".to_vec()),
                ),
                ("modal", OptionValue::Flag(true)),
            ]),
        );
        assert_eq!(
            request,
            FolderRequest {
                title: "Choose a folder".into(),
                accept_label: Some("Select".into()),
                multiple: true,
                current_folder: Some("/home/ann".into()),
            }
        );
    }

    #[test]
    fn values_of_the_wrong_type_count_as_absent() {
        let request = folder_request(
            "",
            options(&[
                ("accept_label", OptionValue::Flag(true)),
                ("multiple", OptionValue::Text("yes".into())),
                ("current_folder", OptionValue::Text("/home/ann".into())),
            ]),
        );
        assert_eq!(request.accept_label, None);
        assert!(!request.multiple);
        assert_eq!(request.current_folder, None);
    }

    #[test]
    fn folders_must_be_absolute_clean_and_utf8() {
        let folder = |bytes: &[u8]| {
            folder_request(
                "",
                options(&[("current_folder", OptionValue::Bytes(bytes.to_vec()))]),
            )
            .current_folder
        };
        assert_eq!(
            folder("/srv/專案\0".as_bytes()).as_deref(),
            Some("/srv/專案")
        );
        assert_eq!(folder(b"/srv"), Some("/srv".into()));
        assert_eq!(folder(b"relative/path\0"), None);
        assert_eq!(folder(b"/srv/../etc\0"), None);
        assert_eq!(folder(b"/srv//x\0"), None);
        assert_eq!(folder(b"/\0"), None);
        assert_eq!(folder(b"/srv/\xff\0"), None);
        assert_eq!(folder(b"/srv\0/x\0"), None);
        assert_eq!(folder(b"\0"), None);
        assert_eq!(folder(b""), None);
    }

    #[test]
    fn text_is_clamped_to_the_wire_limits() {
        let long = "字".repeat(MAX_TITLE_CHARS + 10);
        let request = folder_request(
            &long,
            options(&[(
                "accept_label",
                OptionValue::Text("x".repeat(MAX_LABEL_CHARS * 2)),
            )]),
        );
        assert_eq!(request.title.chars().count(), MAX_TITLE_CHARS);
        assert_eq!(
            request.accept_label.map(|label| label.chars().count()),
            Some(MAX_LABEL_CHARS)
        );
    }

    #[test]
    fn labels_lose_their_shortcut_marks() {
        let label = |text: &str| {
            folder_request(
                "",
                options(&[("accept_label", OptionValue::Text(text.into()))]),
            )
            .accept_label
        };
        assert_eq!(label("_Open").as_deref(), Some("Open"));
        assert_eq!(label("snake__case").as_deref(), Some("snake_case"));
        assert_eq!(label("選擇").as_deref(), Some("選擇"));
        assert_eq!(label("_"), None);
        assert_eq!(label("  "), None);
    }
}
