//! How the account's agy is signed in, and out of its Google account again. The app never reads
//! a sign-in: agy keeps it, and says itself whether Google still takes it (`agy login --status`).

use std::time::Duration;

use cm_guest::{GuestClient, Output, RunOpts};

use super::{LAUNCHER, script};
use crate::error::{InstanceError, Result, excerpt};

const TIMEOUT: Duration = Duration::from_secs(30);

/// What there is of a sign-in. It says nothing of whether anybody takes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgyKept {
    Nothing,
    ApiKey {
        /// Where the key goes when that is not Google: the host alone, with its port where the
        /// address names one.
        host: Option<String>,
    },
    Google,
}

pub(super) async fn kept(client: &GuestClient) -> Result<AgyKept> {
    let output = client.run(&kept_script(""), options()).await?;
    let said = output.stdout_text();
    let line = said.lines().next().unwrap_or_default().trim_end();
    match (output.status.is_success(), line.split_once(' ')) {
        (true, None) if line == "nothing" => Ok(AgyKept::Nothing),
        (true, None) if line == "google" => Ok(AgyKept::Google),
        (true, None) if line == "key" => Ok(AgyKept::ApiKey { host: None }),
        (true, Some(("key", host))) => Ok(AgyKept::ApiKey {
            host: Some(host.to_owned()),
        }),
        _ => Err(failed("looking at agy's sign-in", &output)),
    }
}

pub(super) async fn forget_account(client: &GuestClient) -> Result<()> {
    let output = client.run(&forget_script(""), options()).await?;
    match output.status.is_success() {
        true => Ok(()),
        false => Err(failed("signing agy out", &output)),
    }
}

pub(super) fn options() -> RunOpts {
    RunOpts {
        timeout: TIMEOUT,
        max_output: 4 * 1024,
        ..RunOpts::default()
    }
}

pub(super) fn failed(action: &'static str, output: &Output) -> InstanceError {
    InstanceError::GuestCommand {
        action,
        detail: format!("{:?}: {}", output.status, excerpt(&output.stderr_text())),
    }
}

/// `root` is empty but for the tests.
pub(super) fn kept_script(root: &str) -> String {
    script("sign-in", &[("root", root)], include_str!("sign_in.sh"))
}

pub(super) fn forget_script(root: &str) -> String {
    let told = [("root", root), ("launcher", LAUNCHER)];
    script("sign-out", &told, include_str!("sign_out.sh"))
}
