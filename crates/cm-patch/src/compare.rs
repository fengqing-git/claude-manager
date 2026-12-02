//! Whether two bundles are the same, for checking a patch before it is published.

use std::path::Path;

use crate::PatchError;
use crate::tree::{Node, file_sha256, scan};

/// `left` and `right` hold the same folders, links and modes, and files byte for byte.
pub fn compare(left: &Path, right: &Path) -> Result<(), PatchError> {
    let before = scan(left)?;
    let after = scan(right)?;
    if let Some(path) = before
        .keys()
        .chain(after.keys())
        .find(|path| before.get(*path) != after.get(*path))
    {
        return Err(PatchError::Differs(path.clone()));
    }
    for (path, node) in &before {
        if matches!(node, Node::File { .. })
            && file_sha256(&left.join(path))?.0 != file_sha256(&right.join(path))?.0
        {
            return Err(PatchError::Differs(path.clone()));
        }
    }
    Ok(())
}
