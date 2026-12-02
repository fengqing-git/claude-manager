//! A sign-in an agent keeps in a file: read whole off the async threads, capped, held in memory
//! that is wiped when dropped. Only the access token and its own expiry are taken; a refresh
//! token is never read into anything.

use std::io::Read;
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use secrecy::SecretString;
use serde::Deserialize;
use serde_json::Value;
use zeroize::Zeroizing;

use super::super::window::{Failure, time_of};
use super::Place;

/// Agents' credential files are a few hundred bytes.
pub(super) const MAX_FILE_BYTES: u64 = 64 * 1024;

/// A folder an agent's variable names, when it is an absolute path: a relative one would be
/// relative to wherever the agent was started.
pub(super) fn folder(place: &Place, name: &str) -> Option<PathBuf> {
    let path = PathBuf::from(place.var(name)?);
    path.is_absolute().then_some(path)
}

/// The whole file, `None` when it is not there. Blocking.
pub(super) fn read_small(path: &Path, cap: u64) -> Result<Option<Zeroizing<Vec<u8>>>, Failure> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            tracing::debug!(kind = ?error.kind(), "agent quota credential unreadable");
            return Err(Failure::Failed);
        }
    };
    let mut bytes = Zeroizing::new(Vec::new());
    let read = file
        .take(cap + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| {
            tracing::debug!(kind = ?error.kind(), "agent quota credential unreadable");
            Failure::Failed
        })?;
    if u64::try_from(read).map_or(true, |read| read > cap) {
        tracing::debug!("agent quota credential too large");
        return Err(Failure::Failed);
    }
    Ok(Some(bytes))
}

/// Where a token file keeps its expiry.
#[derive(Debug, Clone, Copy)]
pub(super) enum Expiry {
    /// Kimi Code: `expires_at`.
    ExpiresAt,
    /// Gemini CLI: `expiry_date`.
    ExpiryDate,
}

/// An OAuth access token and the time it stops working.
pub(super) struct Token {
    pub(super) access: SecretString,
    pub(super) expires_at: Option<Timestamp>,
}

impl Token {
    /// The token in `path` under `access_token`, with its expiry (epoch seconds, or milliseconds
    /// above 1e11). `Missing` without one, `Expired` once it passed.
    pub(super) async fn read(path: PathBuf, expiry: Expiry) -> Result<Self, Failure> {
        let token = tokio::task::spawn_blocking(move || {
            let bytes = read_small(&path, MAX_FILE_BYTES)?.ok_or(Failure::Missing)?;
            Self::parse(&bytes, expiry).ok_or(Failure::Missing)
        })
        .await
        .map_err(|_| Failure::Failed)??;
        if token
            .expires_at
            .is_some_and(|expires_at| expires_at <= Timestamp::now())
        {
            return Err(Failure::Expired);
        }
        Ok(token)
    }

    pub(super) fn parse(bytes: &[u8], expiry: Expiry) -> Option<Self> {
        #[derive(Deserialize)]
        struct File {
            access_token: Option<String>,
            expires_at: Option<Value>,
            expiry_date: Option<Value>,
        }
        let file: File = serde_json::from_slice(bytes).ok()?;
        let access = file.access_token.map(Zeroizing::new)?;
        let access = access.trim();
        if access.is_empty() {
            return None;
        }
        let expiry = match expiry {
            Expiry::ExpiresAt => file.expires_at,
            Expiry::ExpiryDate => file.expiry_date,
        };
        Some(Self {
            access: SecretString::from(access.to_owned()),
            expires_at: expiry.as_ref().and_then(time_of),
        })
    }
}

#[cfg(test)]
mod tests {
    use secrecy::ExposeSecret;

    use super::*;

    #[test]
    fn takes_the_access_token_and_its_expiry_in_seconds_or_milliseconds() {
        let seconds = Token::parse(
            br#"{"access_token":"tok","refresh_token":"never","expires_at":1900000000}"#,
            Expiry::ExpiresAt,
        )
        .unwrap();
        assert_eq!(seconds.access.expose_secret(), "tok");
        assert_eq!(
            seconds.expires_at,
            Timestamp::from_second(1_900_000_000).ok()
        );
        let milliseconds = Token::parse(
            br#"{"access_token":"tok","expiry_date":1900000000123}"#,
            Expiry::ExpiryDate,
        )
        .unwrap();
        assert_eq!(
            milliseconds.expires_at,
            Timestamp::from_millisecond(1_900_000_000_123).ok()
        );
        assert!(Token::parse(br#"{"access_token":"  "}"#, Expiry::ExpiresAt).is_none());
        assert!(Token::parse(br#"{"api_key":"x"}"#, Expiry::ExpiresAt).is_none());
        assert!(Token::parse(b"not json", Expiry::ExpiresAt).is_none());
    }

    #[test]
    fn a_file_over_the_cap_is_refused_and_a_missing_one_is_none() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("creds.json");
        assert!(matches!(read_small(&path, 8), Ok(None)));
        std::fs::write(&path, b"123456789").unwrap();
        assert_eq!(read_small(&path, 8).err(), Some(Failure::Failed));
        assert_eq!(
            read_small(&path, 9).unwrap().unwrap().as_slice(),
            b"123456789"
        );
    }
}
