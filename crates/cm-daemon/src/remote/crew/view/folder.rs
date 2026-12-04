//! A folder of this computer as a phone reads it. Its id stands for its path and says nothing of
//! it; a phone's id is looked for among the folders it may name, so one it made up finds nothing.

use std::path::Path;

use cm_remote::api::{ApiError, CrewFolder, Missing};
use sha2::{Digest, Sha256};

use crate::remote::api::machine::{folder_name, shown_location};

/// Bytes of a path's hash an id keeps.
const ID_BYTES: usize = 12;

pub(crate) fn id_of(path: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(b"cm crew folder v1\0");
    hash.update(path.as_bytes());
    let digest = hash.finalize();
    digest[..ID_BYTES]
        .iter()
        .fold("p".to_owned(), |mut id, byte| {
            id.push_str(&format!("{byte:02x}"));
            id
        })
}

pub(crate) fn folder(path: &str, home: &Path) -> CrewFolder {
    CrewFolder {
        id: id_of(path),
        name: folder_name(path),
        location: shown_location(parent(path), home),
    }
}

/// Where a folder is: its parent.
fn parent(path: &str) -> &str {
    let path = path.trim_end_matches(['/', '\\']);
    match path.rfind(['/', '\\']) {
        Some(0) => &path[..1],
        Some(at) => &path[..at],
        None => "",
    }
}

/// The one of `paths` that `id` names.
pub(crate) fn find<'a>(
    id: &str,
    paths: impl IntoIterator<Item = &'a str>,
) -> Result<&'a str, ApiError> {
    paths
        .into_iter()
        .find(|path| id_of(path) == id)
        .ok_or(ApiError::NotFound {
            what: Missing::Folder,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_named_by_an_id_that_says_nothing_of_its_path() {
        let shown = folder("/Users/me/Developer/app", Path::new("/Users/me"));
        assert_eq!(
            (shown.name.as_str(), shown.location.as_str()),
            ("app", "~/Developer")
        );
        assert!(cm_chat_proto::limits::is_valid_key(&shown.id));
        assert!(!shown.id.contains("app"));
        let paths = ["/Users/me/Developer", "/Users/me/Developer/app"];
        assert_eq!(find(&shown.id, paths), Ok("/Users/me/Developer/app"));
        assert!(find("p00", paths).is_err());
        assert!(find("/Users/me/Developer/app", paths).is_err());
    }

    #[test]
    fn a_folder_at_the_root_is_in_it() {
        assert_eq!(folder("/work", Path::new("/Users/me")).location, "/");
        assert_eq!(
            folder("C:\\work", Path::new("C:\\Users\\me")).location,
            "C:"
        );
    }
}
