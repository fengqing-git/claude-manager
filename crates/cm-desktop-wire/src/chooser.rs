//! Claude Desktop's folder chooser, answered on this computer: Linux asks for folders with
//! `choose_folders`, this computer shows its own picker and answers with Linux paths. While a
//! chooser is open, the picker may list Linux's own folders.

use serde::{Deserialize, Serialize};

use crate::transfer::{is_absolute_clean, is_file_name};
use crate::{MAX_TITLE_CHARS, WireError};

/// The label of the chooser's accept button, in characters.
pub const MAX_LABEL_CHARS: usize = 128;
/// Folders in one answer.
pub const MAX_CHOSEN_FOLDERS: usize = 32;
/// Folders in one listing; a folder with more is listed in part.
pub const MAX_LISTING_ENTRIES: usize = 4096;

/// Why a Linux folder could not be listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListingError {
    Missing,
    Denied,
    NotFolder,
    /// No chooser is open, so Linux lists nothing.
    Closed,
    Failed,
}

pub(crate) fn check_request(
    title: &str,
    accept_label: Option<&str>,
    current_folder: Option<&str>,
    home: &str,
) -> Result<(), WireError> {
    let invalid = |reason: &'static str| Err(WireError::Invalid(reason));
    if title.chars().count() > MAX_TITLE_CHARS {
        return invalid("chooser title too long");
    }
    if accept_label.is_some_and(|label| label.chars().count() > MAX_LABEL_CHARS) {
        return invalid("chooser label too long");
    }
    if current_folder.is_some_and(|folder| !is_absolute_clean(folder)) {
        return invalid("chooser folder not absolute and clean");
    }
    if !is_absolute_clean(home) {
        return invalid("home folder not absolute and clean");
    }
    Ok(())
}

pub(crate) fn check_listing(
    path: &str,
    entries: &[String],
    error: Option<ListingError>,
) -> Result<(), WireError> {
    let invalid = |reason: &'static str| Err(WireError::Invalid(reason));
    if path != "/" && !is_absolute_clean(path) {
        return invalid("listed folder not absolute and clean");
    }
    if entries.len() > MAX_LISTING_ENTRIES {
        return invalid("too many listed folders");
    }
    if error.is_some() && !entries.is_empty() {
        return invalid("a failed listing with folders");
    }
    if !entries.iter().all(|name| is_file_name(name)) {
        return invalid("listed folder name not plain");
    }
    Ok(())
}

pub(crate) fn check_chosen(folders: &[String]) -> Result<(), WireError> {
    if folders.len() > MAX_CHOSEN_FOLDERS {
        return Err(WireError::Invalid("too many chosen folders"));
    }
    if !folders.iter().all(|folder| is_absolute_clean(folder)) {
        return Err(WireError::Invalid("chosen folder not absolute and clean"));
    }
    Ok(())
}

pub(crate) fn check_list(path: &str) -> Result<(), WireError> {
    if path == "/" || is_absolute_clean(path) {
        Ok(())
    } else {
        Err(WireError::Invalid("folder to list not absolute and clean"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_name_clean_folders() {
        assert!(
            check_request(
                "Choose a folder",
                Some("Open"),
                Some("/home/ann"),
                "/home/ann"
            )
            .is_ok()
        );
        assert!(check_request("", None, None, "/home/ann").is_ok());
        assert!(check_request("t", None, Some("home/ann"), "/home/ann").is_err());
        assert!(check_request("t", None, None, "/home/../root").is_err());
        assert!(check_request("t", Some(&"x".repeat(MAX_LABEL_CHARS + 1)), None, "/h").is_err());
        assert!(check_request(&"x".repeat(MAX_TITLE_CHARS + 1), None, None, "/h").is_err());
    }

    #[test]
    fn listings_hold_plain_names_only() {
        let names = |list: &[&str]| {
            list.iter()
                .map(|name| (*name).to_owned())
                .collect::<Vec<_>>()
        };
        assert!(check_listing("/", &names(&["home", "專案"]), None).is_ok());
        assert!(check_listing("/home/ann", &[], Some(ListingError::Denied)).is_ok());
        assert!(check_listing("/home/ann", &names(&["a"]), Some(ListingError::Failed)).is_err());
        assert!(check_listing("/home/ann", &names(&["../etc"]), None).is_err());
        assert!(check_listing("/home/ann", &names(&["a\nb"]), None).is_err());
        assert!(check_listing("home", &[], None).is_err());
        let many = vec!["a".to_owned(); MAX_LISTING_ENTRIES + 1];
        assert!(check_listing("/", &many, None).is_err());
    }

    #[test]
    fn answers_are_clean_linux_paths() {
        assert!(check_chosen(&[]).is_ok());
        assert!(check_chosen(&["/Users/me/專案".to_owned()]).is_ok());
        assert!(check_chosen(&["/mnt/cm-host/c/Users/me".to_owned()]).is_ok());
        assert!(check_chosen(&["relative".to_owned()]).is_err());
        assert!(check_chosen(&vec!["/a".to_owned(); MAX_CHOSEN_FOLDERS + 1]).is_err());
        assert!(check_list("/").is_ok());
        assert!(check_list("/home/ann/..").is_err());
    }
}
