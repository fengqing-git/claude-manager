//! Receiver plugins: packages a seat's receiver has installed in the account's Linux as root.
//!
//! `helper.py` does the work in Linux under `sudo -n`, with the zip on its stdin: it checks
//! the package again, unpacks it into `/var/lib/cm/plugins/<id>/` without following links,
//! runs its `install.sh` with a time limit, and keeps a `state.json` that `status` lists. See
//! `docs/receiver-plugins.md`.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_guest::RunOpts;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::error::{InstanceError, Result};
use crate::machine::Machine;
use crate::runtime::Inner;

const HELPER: &str = include_str!("helper.py");
const MAX_ZIP: usize = 16 << 20;
const STATUS_TIMEOUT: Duration = Duration::from_secs(30);
/// The helper waits up to 10 s for another operation, gives `install.sh` 300 s and ends its
/// process group within a few more.
const INSTALL_TIMEOUT: Duration = Duration::from_secs(330);
/// The same for `uninstall.sh`, which gets 120 s.
const REMOVE_TIMEOUT: Duration = Duration::from_secs(150);
/// An answer with 4 KiB of output, every character escaped.
const MAX_ANSWER: usize = 64 * 1024;
/// Up to 64 records like that.
const MAX_STATUS: usize = 2 << 20;

/// A plugin package as the server signed it, with the zip it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginPackage {
    pub id: Uuid,
    pub name: String,
    /// Lowercase hex SHA-256 of `zip`.
    pub sha256: String,
    pub zip: Bytes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PluginState {
    Installed,
    Failed,
}

/// One plugin's `state.json` in Linux: how its last install went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledPlugin {
    pub id: Uuid,
    pub name: String,
    /// The package the last install was of. For a failed upgrade `files/` still holds the one
    /// that installed before; a failed first install keeps this package there, so a removal
    /// still runs its `uninstall.sh`.
    pub sha256: String,
    pub state: PluginState,
    /// `None` when a signal or the time limit ended the script.
    pub exit_code: Option<i32>,
    /// The last 4 KiB of the script's output, without control characters.
    pub output: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallOutcome {
    Installed,
    /// `install.sh` failed or ran out of time; what was installed before stays, or with
    /// nothing before, this package does, for a removal to run its `uninstall.sh`.
    Failed {
        exit_code: Option<i32>,
        output: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoveOutcome {
    Removed,
    /// `uninstall.sh` failed or ran out of time; the plugin's files are gone all the same.
    UninstallFailed {
        exit_code: Option<i32>,
        output: String,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    id: Uuid,
    name: String,
    sha256: String,
    state: PluginState,
    exit_code: Option<i32>,
    output: String,
}

#[derive(Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
enum InstallAnswer {
    Installed {
        #[serde(default)]
        skipped: bool,
    },
    Failed {
        #[serde(rename = "exitCode")]
        exit_code: Option<i32>,
        output: String,
    },
}

#[derive(Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
enum RemoveAnswer {
    Removed,
    UninstallFailed {
        #[serde(rename = "exitCode")]
        exit_code: Option<i32>,
        output: String,
    },
}

pub(crate) async fn status(inner: &Arc<Inner>) -> Result<Vec<InstalledPlugin>> {
    let machine = inner.ready_machine()?;
    let output = run(
        &machine,
        "status",
        &[],
        Bytes::new(),
        STATUS_TIMEOUT,
        MAX_STATUS,
        "listing the receiver plugins",
    )
    .await?;
    parse_status(&output).ok_or_else(|| unexpected("listing the receiver plugins"))
}

/// Installs `plugin`, or upgrades it to a new package, unless that package is installed.
pub(crate) async fn install(inner: &Arc<Inner>, plugin: &PluginPackage) -> Result<InstallOutcome> {
    check(plugin).await?;
    let machine = inner.ready_machine()?;
    let user = account_user(&machine)?;
    let arguments = [
        plugin.id.to_string(),
        plugin.name.clone(),
        plugin.sha256.clone(),
        user,
    ];
    let output = run(
        &machine,
        "install",
        &arguments,
        plugin.zip.clone(),
        INSTALL_TIMEOUT,
        MAX_ANSWER,
        "installing a receiver plugin",
    )
    .await?;
    match first_line(&output) {
        Some(InstallAnswer::Installed { skipped }) => {
            if skipped {
                tracing::debug!(plugin = %plugin.id, "receiver plugin already installed");
            }
            Ok(InstallOutcome::Installed)
        }
        Some(InstallAnswer::Failed { exit_code, output }) => {
            Ok(InstallOutcome::Failed { exit_code, output })
        }
        None => Err(unexpected("installing a receiver plugin")),
    }
}

/// Runs the plugin's `uninstall.sh` if it has one, then deletes it; a plugin Linux has no
/// trace of is removed already.
pub(crate) async fn remove(inner: &Arc<Inner>, id: Uuid) -> Result<RemoveOutcome> {
    let machine = inner.ready_machine()?;
    let arguments = [id.to_string(), account_user(&machine)?];
    let output = run(
        &machine,
        "remove",
        &arguments,
        Bytes::new(),
        REMOVE_TIMEOUT,
        MAX_ANSWER,
        "removing a receiver plugin",
    )
    .await?;
    match first_line(&output) {
        Some(RemoveAnswer::Removed) => Ok(RemoveOutcome::Removed),
        Some(RemoveAnswer::UninstallFailed { exit_code, output }) => {
            Ok(RemoveOutcome::UninstallFailed { exit_code, output })
        }
        None => Err(unexpected("removing a receiver plugin")),
    }
}

/// What the helper checks too, so a bad package never reaches Linux.
async fn check(plugin: &PluginPackage) -> Result<()> {
    if !is_name(&plugin.name) {
        return Err(InstanceError::InvalidPlugin("name"));
    }
    if !is_sha256(&plugin.sha256) {
        return Err(InstanceError::InvalidPlugin("sha256"));
    }
    if plugin.zip.len() > MAX_ZIP {
        return Err(InstanceError::InvalidPlugin("package too large"));
    }
    let zip = plugin.zip.clone();
    let digest = tokio::task::spawn_blocking(move || hex(&Sha256::digest(&zip)))
        .await
        .map_err(InstanceError::join("checking a receiver plugin"))?;
    if digest != plugin.sha256 {
        return Err(InstanceError::InvalidPlugin("sha256 mismatch"));
    }
    Ok(())
}

/// The Linux user Claude Code runs as: the one Claude Manager signs in as.
fn account_user(machine: &Machine) -> Result<String> {
    let user = &machine.auth().user;
    if is_user(user) {
        Ok(user.clone())
    } else {
        Err(InstanceError::InvalidPlugin("Linux user name"))
    }
}

/// `[a-z0-9][a-z0-9._-]{0,63}`
fn is_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    (1..=64).contains(&bytes.len())
        && matches!(bytes[0], b'a'..=b'z' | b'0'..=b'9')
        && bytes
            .iter()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'-'))
}

fn is_sha256(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// `[a-z_][a-z0-9_-]{0,31}`
fn is_user(user: &str) -> bool {
    let bytes = user.as_bytes();
    (1..=32).contains(&bytes.len())
        && matches!(bytes[0], b'a'..=b'z' | b'_')
        && bytes
            .iter()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Every well-formed record of the answer; `None` if the answer is not a list.
fn parse_status(output: &str) -> Option<Vec<InstalledPlugin>> {
    let records: Vec<serde_json::Value> = serde_json::from_str(output.lines().next()?).ok()?;
    Some(
        records
            .into_iter()
            .filter_map(|value| serde_json::from_value::<Record>(value).ok())
            .filter(|record| is_name(&record.name) && is_sha256(&record.sha256))
            .map(|record| InstalledPlugin {
                id: record.id,
                name: record.name,
                sha256: record.sha256,
                state: record.state,
                exit_code: record.exit_code,
                output: record.output,
            })
            .collect(),
    )
}

fn first_line<T: serde::de::DeserializeOwned>(output: &str) -> Option<T> {
    serde_json::from_str(output.lines().next()?).ok()
}

async fn run(
    machine: &Machine,
    operation: &str,
    arguments: &[String],
    input: Bytes,
    timeout: Duration,
    max_output: usize,
    action: &'static str,
) -> Result<String> {
    let client = machine.connected_client().await?;
    let options = RunOpts {
        sudo: true,
        timeout,
        max_output,
        ..RunOpts::default()
    };
    let output = client
        .run_with_input(&command(operation, arguments), input, options)
        .await?;
    if !output.status.is_success() || output.truncated {
        return Err(InstanceError::GuestCommand {
            action,
            detail: cm_guest::excerpt(&output.stderr_text()),
        });
    }
    Ok(output.stdout_text())
}

/// The marker line names the operation, so a log of guest commands says which one ran. Every
/// argument was checked against its pattern, and is quoted all the same.
fn command(operation: &str, arguments: &[String]) -> String {
    let mut command = format!(
        "# cm-plugins: {operation}\n/usr/bin/python3 -I -S -c {} {operation}",
        cm_guest::quote(HELPER)
    );
    for argument in arguments {
        command.push(' ');
        command.push_str(&cm_guest::quote(argument));
    }
    command
}

fn unexpected(action: &'static str) -> InstanceError {
    InstanceError::GuestCommand {
        action,
        detail: "unexpected answer from Linux".to_owned(),
    }
}

#[cfg(test)]
mod tests;
