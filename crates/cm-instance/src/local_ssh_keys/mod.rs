//! Which keys may sign in to the account's Linux with an ordinary SSH client on this
//! computer: the lines of the Linux user's `~/.ssh/authorized_keys` that carry the comment
//! `cm-local-access`.
//!
//! A Python helper runs as that user over the account's SSH connection, never through sudo,
//! so whatever it creates belongs to the user. It adds and removes only those lines, never
//! follows a symbolic link, replaces only a regular file, and swaps a complete file in with
//! `rename(2)`. The key Claude Manager itself signs in with lives in the same file, so the
//! helper puts the old file back when the new one lost a line that was not ours.

mod public_key;
mod recorded;

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_guest::RunOpts;
use serde::Deserialize;

pub use self::public_key::PublicKeyProblem;
pub use self::recorded::{GuestSshIdentity, recorded_ssh_identity};
use crate::error::{InstanceError, Result};
use crate::runtime::Inner;

/// The most keys one account accepts; the helper holds the same limit.
pub const MAX_LOCAL_SSH_KEYS: usize = 16;
const SCRIPT: &str = include_str!("authorized_keys.py");
const ACTION: &str = "updating authorized_keys";
const TIMEOUT: Duration = Duration::from_secs(20);
const MAX_ANSWER: usize = 1024;

#[derive(Debug, thiserror::Error)]
pub enum LocalSshKeysError {
    #[error("{count} keys were given; an account accepts at most {MAX_LOCAL_SSH_KEYS}")]
    TooManyKeys { count: usize },

    /// `index` counts from zero in the list that was given.
    #[error("key {} is not accepted", .index + 1)]
    InvalidKey {
        index: usize,
        #[source]
        problem: PublicKeyProblem,
    },

    #[error("the account's recorded host key cannot be used")]
    InvalidHostKey(#[source] PublicKeyProblem),

    /// `reason`: `folder` (`~/.ssh` is a link or not a folder), `owner` (the folder or the
    /// file belongs to another user), `link`, `special` (not a regular file), `size`.
    #[error("~/.ssh/authorized_keys in Linux cannot be edited here ({reason})")]
    Unsupported { reason: &'static str },

    #[error(
        "the new ~/.ssh/authorized_keys in Linux did not hold what it should; the previous file is back in place"
    )]
    Reverted,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum Report {
    Saved,
    Reverted,
    Refused { reason: Refusal },
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Refusal {
    Folder,
    Owner,
    Link,
    Special,
    Size,
}

/// Makes `keys` the only ones of ours in `authorized_keys`. Runs to the end even if the
/// caller gives up, so an update is never cut short.
pub(crate) async fn set(inner: &Arc<Inner>, keys: &[String]) -> Result<()> {
    let input = request(keys)?;
    let client = inner.ready_machine()?.connected_client().await?;
    let hold = inner.activity.hold();
    tokio::spawn(async move {
        let _hold = hold;
        let output = client.run_with_input(&command(), input, options()).await?;
        if !output.status.is_success() || output.truncated {
            return Err(InstanceError::GuestCommand {
                action: ACTION,
                detail: cm_guest::excerpt(&output.stderr_text()),
            });
        }
        parse(&output.stdout)
    })
    .await
    .map_err(InstanceError::join(ACTION))?
}

/// The helper's input: one JSON line with the key data of each distinct key.
fn request(keys: &[String]) -> Result<Bytes, LocalSshKeysError> {
    if keys.len() > MAX_LOCAL_SSH_KEYS {
        return Err(LocalSshKeysError::TooManyKeys { count: keys.len() });
    }
    let mut distinct = Vec::with_capacity(keys.len());
    for (index, key) in keys.iter().enumerate() {
        let data = public_key::key_data(key)
            .map_err(|problem| LocalSshKeysError::InvalidKey { index, problem })?;
        if !distinct.contains(&data) {
            distinct.push(data);
        }
    }
    let mut line = serde_json::json!({ "keys": distinct }).to_string();
    line.push('\n');
    Ok(Bytes::from(line))
}

/// The helper answers with exactly one JSON line.
fn parse(stdout: &[u8]) -> Result<()> {
    let line = stdout
        .strip_suffix(b"\n")
        .filter(|line| !line.contains(&b'\n'))
        .ok_or_else(|| unexpected("not one line"))?;
    let report = serde_json::from_slice(line).map_err(|error| unexpected(&error.to_string()))?;
    match report {
        Report::Saved => Ok(()),
        Report::Reverted => Err(LocalSshKeysError::Reverted.into()),
        Report::Refused { reason } => {
            let reason = match reason {
                Refusal::Folder => "folder",
                Refusal::Owner => "owner",
                Refusal::Link => "link",
                Refusal::Special => "special",
                Refusal::Size => "size",
            };
            Err(LocalSshKeysError::Unsupported { reason }.into())
        }
    }
}

fn unexpected(problem: &str) -> InstanceError {
    InstanceError::GuestCommand {
        action: ACTION,
        detail: cm_guest::excerpt(&format!("unexpected answer from Linux: {problem}")),
    }
}

fn command() -> String {
    format!("python3 -I -c {}", cm_guest::quote(SCRIPT))
}

fn options() -> RunOpts {
    RunOpts {
        timeout: TIMEOUT,
        max_output: MAX_ANSWER,
        ..RunOpts::default()
    }
}

#[cfg(test)]
mod tests;
