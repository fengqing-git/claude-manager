//! The `plugins` of `GET /v1/monitoring`: one server-signed document per plugin, issued
//! with each answer. Each is verified with the server's keys and checked on its own; one that
//! fails is skipped with a warning and never costs the others' installs, but the list then
//! removes nothing, since the skipped one may be a plugin a seat still has. A document issued
//! long ago is refused, so an old answer played back cannot bring back a plugin since removed
//! or replaced.

use std::collections::HashSet;
use std::sync::Arc;

use jiff::{SignedDuration, Timestamp};
use serde_json::Value;
use uuid::Uuid;

use super::package;
use crate::auth::SigningKeys;
use crate::auth::signed::{MonitorPluginPayload, Signed, SignedError};

/// Documents read from one list; more than any server sends.
const MAX_DOCUMENTS: usize = 1000;
/// A document carries every seat hash of its receiver.
const MAX_DOCUMENT: usize = 8 * 1024 * 1024;
const MAX_HASHES: usize = 100_000;
const MAX_NAME: usize = 64;
/// How old, by this computer's clock, a document may be, and how far ahead of it.
const MAX_AGE: SignedDuration = SignedDuration::from_hours(24);
const MAX_AHEAD: SignedDuration = SignedDuration::from_hours(1);

/// A plugin the server signed, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Plugin {
    pub(crate) id: Uuid,
    pub(crate) name: String,
    /// Lowercase hex.
    pub(crate) sha256: String,
    pub(crate) size: u64,
    /// The seats it is for, lowercase; shared by every copy.
    hashes: Arc<HashSet<String>>,
}

impl Plugin {
    /// Whether the seat hashed as `hash` (lowercase) is to have it.
    pub(crate) fn is_for(&self, hash: &str) -> bool {
        self.hashes.contains(hash)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Rejected {
    #[error("it is not a signed document")]
    Shape,
    #[error(transparent)]
    Signed(#[from] SignedError),
    #[error(
        "its name is not 1 to 64 of a-z, 0-9, '.', '_' and '-', starting with a letter or digit"
    )]
    Name,
    #[error("its sha256 is not 64 hex digits")]
    Sha256,
    #[error("its size is not between 1 byte and 16 MiB")]
    Size,
    #[error("a seat hash is not 64 hex digits")]
    Hash,
    #[error("it lists more than {MAX_HASHES} seats")]
    TooManyHashes,
    #[error("another document has the same id")]
    Duplicate,
    #[error("it was issued more than a day ago")]
    Stale,
    #[error("it was issued more than an hour from now")]
    Ahead,
}

/// The plugins of one list.
#[derive(Debug)]
pub(crate) struct Verified {
    /// The documents that verify and pass every check, in the order listed.
    pub(crate) plugins: Vec<Plugin>,
    /// Whether every document did, so the list may remove what it no longer names.
    pub(crate) is_whole: bool,
}

/// The documents that verify and pass every check as of `now`, in the order listed.
pub(crate) fn verify(documents: Vec<Value>, keys: &SigningKeys, now: Timestamp) -> Verified {
    let mut skipped = documents.len().saturating_sub(MAX_DOCUMENTS);
    if skipped > 0 {
        tracing::warn!(
            count = documents.len(),
            "the list names too many receiver plugins; reading the first {MAX_DOCUMENTS}"
        );
    }
    let mut plugins: Vec<Plugin> = Vec::new();
    for (index, document) in documents.into_iter().take(MAX_DOCUMENTS).enumerate() {
        let checked = open(document, keys, now).and_then(|plugin| {
            if plugins.iter().any(|other| other.id == plugin.id) {
                Err(Rejected::Duplicate)
            } else {
                Ok(plugin)
            }
        });
        match checked {
            Ok(plugin) => plugins.push(plugin),
            Err(error) => {
                skipped += 1;
                tracing::warn!(index, %error, "skipping a receiver plugin the list names");
            }
        }
    }
    Verified {
        plugins,
        is_whole: skipped == 0,
    }
}

fn open(document: Value, keys: &SigningKeys, now: Timestamp) -> Result<Plugin, Rejected> {
    let signed: Signed = serde_json::from_value(document).map_err(|_| Rejected::Shape)?;
    let payload: MonitorPluginPayload = signed.open_up_to(keys, MAX_DOCUMENT)?;
    if payload.issued_at < now - MAX_AGE {
        return Err(Rejected::Stale);
    }
    if payload.issued_at > now + MAX_AHEAD {
        return Err(Rejected::Ahead);
    }
    if !is_name(&payload.name) {
        return Err(Rejected::Name);
    }
    if !is_digest(&payload.sha256) {
        return Err(Rejected::Sha256);
    }
    if payload.size == 0 || payload.size > package::MAX_SIZE {
        return Err(Rejected::Size);
    }
    if payload.hashes.len() > MAX_HASHES {
        return Err(Rejected::TooManyHashes);
    }
    let hashes = payload
        .hashes
        .iter()
        .map(|hash| {
            is_digest(hash)
                .then(|| hash.to_ascii_lowercase())
                .ok_or(Rejected::Hash)
        })
        .collect::<Result<_, _>>()?;
    Ok(Plugin {
        id: payload.id,
        name: payload.name,
        sha256: payload.sha256.to_ascii_lowercase(),
        size: payload.size,
        hashes: Arc::new(hashes),
    })
}

/// `[a-z0-9][a-z0-9._-]{0,63}`.
fn is_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    let is_allowed = |byte: &u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    bytes.first().is_some_and(is_allowed)
        && bytes.len() <= MAX_NAME
        && bytes
            .iter()
            .all(|byte| is_allowed(byte) || b"._-".contains(byte))
}

fn is_digest(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(test)]
pub(crate) mod testing;

#[cfg(test)]
mod tests;
