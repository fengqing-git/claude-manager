//! Private, real guests and signed browser/MCP resources; never uses an installed daemon.
//! Run the ignored test from a newly signed fixture App with CM_LOCAL_BROWSER_CONFIG.
//! See real_browser_local_services/README.md for the exact asset and cleanup contract.
#![cfg(all(target_os = "macos", feature = "fake"))]

#[path = "real_browser_local_services/assets.rs"]
mod assets;
#[path = "real_browser_local_services/config.rs"]
mod config;
#[path = "real_browser_local_services/daemon.rs"]
mod daemon;
#[path = "real_browser_local_services/exercise.rs"]
mod exercise;
#[path = "real_browser_local_services/generation.rs"]
mod generation;
#[path = "real_browser_local_services/hmr.rs"]
mod hmr;
#[path = "real_browser_local_services/host.rs"]
mod host;
#[path = "real_browser_local_services/management.rs"]
mod management;
#[path = "real_browser_local_services/mcp.rs"]
mod mcp;
#[path = "real_browser_local_services/session.rs"]
mod session;

use std::panic::AssertUnwindSafe;
use std::time::Duration;

use futures::FutureExt;
use serde_json::json;

use config::{Result, save};

#[tokio::test(flavor = "multi_thread")]
#[ignore = "starts two new private guests and signed browsers to validate MCP permission management"]
async fn mcp_manages_only_its_own_local_websites() -> Result<()> {
    management::run().await
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "starts two NEW private VMs and signed real browsers; explicit fixture configuration required"]
async fn guest_host_loopback_sw_revocation_generation_and_hmr_are_isolated() -> Result<()> {
    let seed = config::Seed::read()?;
    let verified = assets::verify(&seed).await?;
    config::private(&seed.root)?;
    let mut report = json!({"v":1,"passed":false,"nonce":seed.nonce,
        "scope":"new private daemon, two new real guests and fresh browser profiles",
        "existing_accounts_touched":false,"clipboard_or_hardware_used":false,
        "external_provider_used":false,"guest_program":"Program::Shell",
        "claude_provision_done":"not_required_or_asserted","assets":verified});
    save(&seed.root.join("receipt.json"), &report)?;
    let mut owned = daemon::Owned::prepare(&seed).await?;
    let attempt = AssertUnwindSafe(tokio::time::timeout(Duration::from_secs(1500), async {
        owned.start(&seed).await?;
        exercise::run(&seed, &mut owned, &mut report).await
    }))
    .catch_unwind()
    .await;
    let outcome = match attempt {
        Ok(Ok(value)) => value,
        Ok(Err(_)) => Err("private acceptance exceeded its total deadline".into()),
        Err(_) => Err("private acceptance panicked; normal cleanup was requested".into()),
    };
    let cleanup = owned.stop(&seed).await;
    report["cleanup"] = cleanup.as_ref().ok().cloned().unwrap_or_else(|| {
        json!({
        "passed":false,"failure":cleanup.as_ref().err()})
    });
    report["passed"] = (outcome.is_ok() && cleanup.is_ok()).into();
    if let Err(error) = &outcome {
        report["failure"] = error.clone().into();
    }
    save(&seed.root.join("receipt.json"), &report)?;
    outcome?;
    cleanup?;
    Ok(())
}
