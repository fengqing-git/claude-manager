//! The store's small files under `<data>/store` and `<cache>/store`: owner-only, read without
//! following links and with a size limit, replaced whole. One that can't be read counts as none.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::auth::{read_private, write_private};
use crate::errors::Chain;

/// The file's JSON, or `None` when there is none or it doesn't read.
pub(super) fn read<T: DeserializeOwned>(path: &Path, limit: u64) -> Option<T> {
    let bytes = read_bytes(path, limit)?;
    serde_json::from_slice(&bytes)
        .inspect_err(|error| {
            tracing::warn!(error = %Chain(error), file = %path.display(), "a store file doesn't read");
        })
        .ok()
}

pub(super) fn read_bytes(path: &Path, limit: u64) -> Option<Vec<u8>> {
    read_private(path, limit)
        .inspect_err(|error| {
            tracing::warn!(error = %Chain(error), file = %path.display(), "a store file can't be read");
        })
        .ok()
        .flatten()
}

/// Replaces the file with `value` as JSON, away from the async threads.
pub(super) async fn write<T: Serialize>(path: PathBuf, value: &T) {
    match serde_json::to_vec(value) {
        Ok(bytes) => write_bytes(path, bytes).await,
        Err(error) => tracing::warn!(error = %Chain(&error), "a store file can't be written"),
    }
}

pub(super) async fn write_bytes(path: PathBuf, bytes: Vec<u8>) {
    let written = tokio::task::spawn_blocking(move || {
        write_private(&path, &bytes).map_err(|error| (path, error))
    })
    .await;
    match written {
        Ok(Ok(())) => {}
        Ok(Err((path, error))) => {
            tracing::warn!(error = %Chain(&error), file = %path.display(), "a store file can't be written");
        }
        Err(error) => tracing::warn!(error = %Chain(&error), "a store file can't be written"),
    }
}
