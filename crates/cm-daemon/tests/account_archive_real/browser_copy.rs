//! Explicit private-app acceptance. No installed account or external site is used.
#[path = "browser_copy/bridge.rs"]
mod bridge;
#[path = "browser_copy/checks.rs"]
mod checks;
#[path = "browser_copy/config.rs"]
mod config;
#[path = "browser_copy/daemon.rs"]
mod daemon;
#[path = "browser_copy/diagnostics.rs"]
mod diagnostics;
#[path = "browser_copy/linux_identity.rs"]
mod linux_identity;
#[path = "browser_copy/mcp.rs"]
mod mcp;
#[path = "browser_copy/profile_canary.rs"]
mod profile_canary;
#[path = "browser_copy/profile_hash.rs"]
mod profile_hash;
#[path = "browser_copy/session_archive.rs"]
mod session_archive;
#[path = "browser_copy/session_commands.rs"]
mod session_commands;
#[path = "browser_copy/session_storage.rs"]
mod session_storage;
#[cfg(test)]
#[path = "browser_copy/session_tests.rs"]
mod session_tests;
#[path = "browser_copy/sessions.rs"]
mod sessions;
#[path = "browser_copy/site.rs"]
mod site;
#[path = "browser_copy/storage.rs"]
mod storage;
#[path = "browser_copy/workflow.rs"]
mod workflow;

use std::panic::AssertUnwindSafe;
use std::time::Duration;

use futures::FutureExt;
use serde_json::json;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires a new private signed fixture App, reviewed assets and CM_ACCOUNT_ARCHIVE_BROWSER_CONFIG; starts only owned VMs"]
async fn encrypted_browser_copy_preserves_login_storage_fingerprint_and_linux() -> super::Result<()>
{
    let seed = config::Seed::read()?;
    let diagnostics = diagnostics::ProfileDiagnostics::install()?;
    seed.create_root()?;
    let mut report = json!({"schema":1,"passed":false,"nonce":seed.nonce,"sourceEncryptionVersion":seed.source_encryption_version,"existingAccountsTouched":false,"externalWebsiteUsed":false,"modelRequests":0,"crossMachineTested":false,
        "assets":{"testProgramSha256":seed.test_program.sha256,"helperSha256":seed.helper.sha256,"coreManifestSha256":seed.core_manifest.sha256,"mcpManifestSha256":seed.mcp_manifest.sha256}});
    let mut owned = workflow::Owned::new(seed);
    let attempt = AssertUnwindSafe(tokio::time::timeout(
        Duration::from_secs(1800),
        owned.run(&mut report),
    ))
    .catch_unwind()
    .await;
    let result = match attempt {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => Err("browser archive acceptance timed out".into()),
        Err(_) => Err("browser archive acceptance panicked".into()),
    };
    let cleanup = owned.close().await;
    report["cleanup"] = cleanup.clone();
    report["nativeProfileDiagnostics"] = diagnostics.snapshot()?;
    report["passed"] = (result.is_ok() && cleanup["passed"] == true).into();
    if let Err(error) = &result {
        report["failure"] = error.clone().into();
    }
    owned.seed.save("receipt.json", &report)?;
    result?;
    config::ensure(cleanup["passed"] == true, "owned_cleanup_failed")
}
