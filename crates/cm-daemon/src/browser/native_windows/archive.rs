use std::io;
use std::sync::Arc;
use std::time::Duration;

use super::process::{BrowserChild, Preparation, start_detached};
use cm_proto::BrowserLeftOut;
use serde::Deserialize;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use super::bundle::Bundle;
use super::session;
use crate::browser::control;
use crate::browser::rekey::{LeftOutReceipt, ProfileCopy, encode};

const OPERATION_LIMIT: Duration = Duration::from_secs(600);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    v: u8,
    event: String,
    profile_crypto: u8,
    format: u8,
    account: String,
    nonce: String,
    stores: u32,
    values: u64,
    #[serde(default)]
    left_out: Option<LeftOutReceipt>,
}

impl Receipt {
    fn validate(self, account: &str, nonce: &str) -> io::Result<BrowserLeftOut> {
        if self.v != 1
            || self.event != "rekey_complete"
            || self.profile_crypto != 1
            || self.format != 1
            || self.account != account
            || self.nonce != nonce
            || self.stores > 100_000
            || self.values > 100_000_000
        {
            return Err(io::Error::other("invalid portable browser receipt"));
        }
        LeftOutReceipt::validate(self.left_out)
    }
}

pub(in crate::browser) async fn rekey(
    copy: ProfileCopy,
    token: &CancellationToken,
) -> io::Result<BrowserLeftOut> {
    #[cfg(test)]
    if let Some(bundle) = super::real_core::rekey_core() {
        return rekey_with_bundle(copy, bundle, token).await;
    }
    session::isolate()
        .await
        .map_err(|_| io::Error::other("browser isolation is unavailable"))?;
    let bundle = tokio::task::spawn_blocking(Bundle::installed)
        .await
        .map_err(io::Error::other)?
        .map_err(|error| super::super::rekey::core_unavailable(&error))?;
    rekey_with_bundle(copy, Arc::new(bundle), token).await
}

pub(super) async fn rekey_with_bundle(
    copy: ProfileCopy,
    bundle: Arc<Bundle>,
    token: &CancellationToken,
) -> io::Result<BrowserLeftOut> {
    if !bundle.profile_crypto
        || !bundle.profile_rekey
        || copy.identity.algorithm_version > bundle.fingerprint_algorithm
    {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "the browser core cannot copy encrypted profiles",
        ));
    }
    let mut random = Zeroizing::new([0_u8; 16]);
    getrandom::fill(random.as_mut()).map_err(io::Error::other)?;
    let nonce = encode(&*random);
    let configuration = copy.configuration(&nonce)?;
    let (mut control, control_child) = cm_platform::private_pipe().await?;
    let (mut network, network_child) = cm_platform::private_pipe().await?;
    let child = start_detached(
        bundle,
        copy.profile.clone(),
        control_child,
        network_child,
        Preparation::ExistingCopy,
    )
    .await?;
    let core_user = child.user().ok();
    let account = copy.target.as_uuid().simple().to_string();
    let operation = async {
        let left_out = exchange(
            &mut control,
            &configuration,
            copy.identity.encryption_version,
            &account,
            &nonce,
        )
        .await?;
        wait_for_exit(&child).await?;
        match child.try_wait()? {
            Some(status) if status.success() => {}
            _ => {
                return Err(io::Error::other(
                    "portable browser conversion did not complete",
                ));
            }
        }
        require_unused(&mut network).await?;
        Ok(left_out)
    };
    let result = tokio::select! {
        () = token.cancelled() => Err(io::Error::new(io::ErrorKind::Interrupted, "browser copy cancelled")),
        result = tokio::time::timeout(OPERATION_LIMIT, operation) => {
            result.unwrap_or_else(|_| Err(io::Error::new(io::ErrorKind::TimedOut, "browser copy timed out")))
        }
    };
    drop(control);
    drop(network);
    if result.is_err() {
        child.terminate();
        // The first failure says what went wrong; dropping the child repeats the termination.
        if let Err(error) = wait_for_exit(&child).await {
            tracing::warn!(%error, "a stopped browser copy has not exited yet");
        }
    }
    if let Err(error) = &result
        && is_unsafe_profile(error)
    {
        super::profile_volume::explain(copy.profile.clone(), core_user).await;
    }
    result
}

/// The core refused the profile with this fixed code, which the reply leaves out.
#[derive(Debug)]
struct Rejected(&'static str);

impl std::fmt::Display for Rejected {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("the browser profile could not be copied completely")
    }
}

impl std::error::Error for Rejected {}

fn is_unsafe_profile(error: &io::Error) -> bool {
    error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<Rejected>())
        .is_some_and(|rejected| rejected.0 == "unsafe_profile")
}

/// The whole conversation of one conversion: acknowledged keys, then its receipt, then EOF.
async fn exchange(
    control: &mut (impl AsyncRead + AsyncWrite + Unpin),
    configuration: &[u8],
    encryption_version: u32,
    account: &str,
    nonce: &str,
) -> io::Result<BrowserLeftOut> {
    control::write(control, configuration).await?;
    let ready = control::read(control).await?;
    reject_profile_error(&ready)?;
    if ready
        != serde_json::json!({"v":1,"event":"encryption_ready","profile_crypto":1,"profile_rekey":1,"encryption_version":encryption_version,"format":1})
    {
        return Err(io::Error::other(
            "portable browser encryption was not acknowledged",
        ));
    }
    let bytes = control::read_bytes(control).await?;
    let frame: serde_json::Value = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
    reject_profile_error(&frame)?;
    let receipt: Receipt = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
    let left_out = receipt.validate(account, nonce)?;
    let mut trailing = [0_u8; 1];
    if control.read(&mut trailing).await? != 0 {
        return Err(io::Error::other("unexpected portable browser response"));
    }
    Ok(left_out)
}

/// A conversion works offline, so its placeholder network channel closes without one byte.
async fn require_unused(network: &mut (impl AsyncRead + Unpin)) -> io::Result<()> {
    let mut unexpected = [0_u8; 1];
    if network.read(&mut unexpected).await? != 0 {
        return Err(io::Error::other(
            "portable browser conversion used its network channel",
        ));
    }
    Ok(())
}

fn reject_profile_error(frame: &serde_json::Value) -> io::Result<()> {
    if frame["v"] != 1 || frame["event"] != "profile_error" {
        return Ok(());
    }
    let code = super::profile_diagnostics::record(frame).unwrap_or("unknown_profile_error");
    let kind = match frame["error"].as_str() {
        Some(
            "device_bound_data"
            | "unsupported_encrypted_file"
            | "unsupported_encrypted_column"
            | "unsupported_database_schema"
            | "unsupported_database_table"
            | "unsupported_encrypted_preference"
            | "unsupported_sync_encryption"
            | "database_version_unsupported"
            | "profile_version_unsupported"
            | "session_format_unsupported"
            | "unsupported_preferences_encryption",
        ) => io::ErrorKind::Unsupported,
        Some("encryption_unavailable" | "preference_identity_unavailable") => {
            io::ErrorKind::PermissionDenied
        }
        _ => io::ErrorKind::InvalidData,
    };
    Err(io::Error::new(kind, Rejected(code)))
}

async fn wait_for_exit(child: &BrowserChild) -> io::Result<()> {
    tokio::time::timeout(Duration::from_secs(3), async {
        while child.try_wait()?.is_none() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        Ok::<_, io::Error>(())
    })
    .await
    .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "portable browser did not exit"))?
}

#[cfg(test)]
#[path = "archive_tests.rs"]
mod tests;
