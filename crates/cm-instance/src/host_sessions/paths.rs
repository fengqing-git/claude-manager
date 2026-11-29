use std::path::{Path, PathBuf};

// Callers still verify canonical paths and identities; only local-drive spelling changes.
pub(super) fn native(path: &Path) -> Option<PathBuf> {
    #[cfg(windows)]
    return crate::guest_path::guest_path(path)
        .and_then(|guest| crate::guest_path::host_path(&guest));
    #[cfg(not(windows))]
    Some(path.to_owned())
}

pub(super) fn project_prefixes(path: &Path) -> Vec<String> {
    let mut spellings = vec![path.to_owned()];
    #[cfg(windows)]
    if let Some(native) = native(path) {
        spellings.push(native);
    }
    spellings.sort();
    spellings.dedup();
    spellings
        .iter()
        .filter_map(|path| path.to_str())
        .map(super::records::project_key)
        .collect()
}
