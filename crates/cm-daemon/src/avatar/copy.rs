//! An account's picture as it travels in account copies and settings backups: the kept PNG
//! in base64 inside the account's record, which older Apps read past.

use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_model::InstanceId;

use super::file::{self, MAX_STORED_BYTES};
use super::picture::{self, Picture};
use crate::errors::Chain;

/// The longest carried picture read back, in base64.
pub(crate) const MAX_ENCODED_LEN: usize = MAX_STORED_BYTES.div_ceil(3) * 4;

/// Blocking. The account's picture in base64, when `version` says it has one and it can be
/// read; an account copy or backup without it is still worth making.
pub(crate) fn encoded(folder: &Path, id: InstanceId, version: Option<&str>) -> Option<String> {
    version?;
    match file::read(folder) {
        Ok(Some(png)) => Some(STANDARD.encode(png)),
        Ok(None) => {
            tracing::warn!(instance = %id, "an account's picture is missing; the copy leaves it out");
            None
        }
        Err(error) => {
            tracing::warn!(instance = %id, error = %Chain(&error), "could not read an account's picture; the copy leaves it out");
            None
        }
    }
}

/// Blocking. A carried picture, checked and written again as any chosen picture is; `None`
/// (logged) for one that can't be used, so the account still arrives, with its initial.
pub(crate) fn decoded(encoded: &str, id: InstanceId) -> Option<Picture> {
    let picture = (encoded.len() <= MAX_ENCODED_LEN)
        .then(|| STANDARD.decode(encoded).ok())
        .flatten()
        .and_then(|bytes| picture::normalize(&bytes, None).ok());
    if picture.is_none() {
        tracing::warn!(instance = %id, "an account's carried picture can't be used; it is left out");
    }
    picture
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::avatar::picture::tests_support::photo;

    #[test]
    fn a_carried_picture_comes_back_the_same() {
        let id = InstanceId::generate();
        let original = picture::normalize(&photo(900, 600), None).unwrap();
        let folder = tempfile::tempdir().unwrap();
        file::write(folder.path(), &original.png).unwrap();
        assert_eq!(
            encoded(folder.path(), id, None),
            None,
            "no version, no picture"
        );
        let carried = encoded(folder.path(), id, Some(&original.version)).unwrap();
        let back = decoded(&carried, id).unwrap();
        assert_eq!(back.version, original.version);
        assert_eq!(back.png, original.png);
    }

    #[test]
    fn what_cannot_be_used_is_left_out() {
        let id = InstanceId::generate();
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(encoded(folder.path(), id, Some("0123456789abcdef")), None);
        assert!(decoded("not base64!", id).is_none());
        assert!(decoded(&STANDARD.encode(b"\x89PNG\r\n\x1a\nbroken"), id).is_none());
        assert!(decoded(&"A".repeat(MAX_ENCODED_LEN + 4), id).is_none());
    }
}
