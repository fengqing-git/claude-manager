//! Patches for app updates (`.cmpatch`, `docs/release.md` 〈增量更新〉): a tar holding
//! `manifest.json`, which describes the whole new bundle, and zstd blobs for the files that
//! changed, most of them made against the installed file. The release side makes them
//! ([`create`]) and checks them ([`apply`], then [`compare`]); the app shell applies them next
//! to the installed bundle and checks the result as it checks a downloaded one (macOS). The
//! Windows setup program instead updates the installation in place ([`inplace`]).
//!
//! Paths use `/`, modes are Unix permission bits; only Unix applies links and modes.

mod apply;
mod codec;
mod compare;
mod create;
pub mod inplace;
mod manifest;
mod paths;
mod tree;

use std::io;
use std::path::{Path, PathBuf};

pub use apply::{Applied, apply, remove_all};
pub use compare::compare;
pub use create::{Summary, create};
pub use manifest::{Entry, FORMAT, Header, Kind, Manifest, ManifestError, Source};

#[derive(Debug, thiserror::Error)]
pub enum PatchError {
    #[error("could not use {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("the patch is malformed: {0}")]
    Malformed(String),
    #[error(transparent)]
    Manifest(#[from] ManifestError),
    #[error("the patch is for {what} {found}, not {expected}")]
    Mismatch {
        what: &'static str,
        found: String,
        expected: String,
    },
    #[error("the installed app lacks {0} as a file")]
    Missing(String),
    #[error("the blob for {path} does not decode: {detail}")]
    Blob { path: String, detail: String },
    #[error("{path} does not match the manifest ({what})")]
    Verify { path: String, what: &'static str },
    #[error("{0} is not a folder, file or link a patch can hold")]
    Unsupported(String),
    #[error("{0} differs between the bundles")]
    Differs(String),
}

impl PatchError {
    pub(crate) fn io(path: &Path, source: io::Error) -> Self {
        Self::Io {
            path: path.to_owned(),
            source,
        }
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests;
