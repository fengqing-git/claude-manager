//! Git in Linux for repositories in folders shared from Windows (docs/vm.md).
//!
//! Git for Windows writes zero for the inode and owner into a repository's index, and a file's
//! creation as its change, and the share shows Linux others, so git in Linux took every tracked
//! file for touched and read it all over the share at each `git status` that may not write the
//! index back: Claude Code's own, as each conversation starts, kept its first answer waiting.
//! `install.py` (as root) has git compare only each file's size and whole-second modification
//! time under the share root, through an `includeIf` in `/etc/gitconfig`. Applied at every boot,
//! and once the first boot installed git; only what differs is written.

use std::time::Duration;

use bytes::Bytes;
use cm_guest::RunOpts;
use serde::{Deserialize, Serialize};

use crate::error::{InstanceError, Result, chain};
use crate::machine::Machine;
use crate::runtime::Inner;

const INSTALL: &str = include_str!("install.py");
/// Where Linux sees the Windows drives (`cm_model::guest_path`).
const SHARE_ROOT: &str = "/mnt/cm-host/";
const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_ANSWER: usize = 4 * 1024;

#[derive(Debug, Serialize)]
struct Request<'a> {
    root: &'a str,
}

#[derive(Debug, Deserialize)]
struct Answer {
    changed: Vec<String>,
}

/// On Windows, has git in Linux trust the shared folders' file times: only Windows shares a folder
/// over sshfs, where git cannot keep its index's file data. A failure is only warned about.
pub(crate) async fn keep(inner: &Inner, machine: &Machine) {
    if cfg!(windows)
        && let Err(error) = apply(inner, machine).await
    {
        inner.warn(format!(
            "cannot set up git for shared folders: {}",
            chain(&error)
        ));
    }
}

/// Puts the settings in place unless Linux already has them.
async fn apply(inner: &Inner, machine: &Machine) -> Result<()> {
    let input = serde_json::to_vec(&Request { root: SHARE_ROOT }).map_err(|error| {
        InstanceError::GuestCommand {
            action: "preparing git for shared folders",
            detail: error.to_string(),
        }
    })?;
    let client = machine.connected_client().await?;
    let options = RunOpts {
        sudo: true,
        timeout: TIMEOUT,
        max_output: MAX_ANSWER,
        ..RunOpts::default()
    };
    let output = client
        .run_with_input(&command(), Bytes::from(input), options)
        .await?;
    if !output.status.is_success() || output.truncated {
        return Err(InstanceError::GuestCommand {
            action: "setting up git for shared folders",
            detail: cm_guest::excerpt(&output.stderr_text()),
        });
    }
    let changed = serde_json::from_str::<Answer>(output.stdout_text().trim())
        .map(|answer| answer.changed)
        .unwrap_or_default();
    tracing::info!(instance = %inner.spec.id, changed = changed.len(), "git in Linux trusts the shared folders' file times");
    Ok(())
}

/// The marker line says what ran in a log of guest commands.
fn command() -> String {
    format!(
        "# cm-shared-git: install\npython3 -I -c {}",
        cm_guest::quote(INSTALL)
    )
}

#[cfg(test)]
mod tests;
