#[path = "management_helpers.rs"]
mod helpers;

use std::panic::AssertUnwindSafe;
use std::time::Duration;

use futures::FutureExt;
use serde_json::{Value, json};

use super::config::{Result, Seed, ensure, save};
use super::daemon::Owned;
use super::host::Host;
use super::mcp::Page;
use super::session::Guest;

pub async fn run() -> Result<()> {
    let seed = Seed::read()?;
    let assets = super::assets::verify(&seed).await?;
    super::config::private(&seed.root)?;
    let mut report = json!({"v":1,"passed":false,"nonce":seed.nonce,
        "scope":"real guest MCP management and signed account browsers",
        "existing_accounts_touched":false,"external_provider_used":false,"assets":assets});
    save(&seed.root.join("receipt.json"), &report)?;
    let mut owned = Owned::prepare(&seed).await?;
    let attempt = AssertUnwindSafe(tokio::time::timeout(Duration::from_secs(900), async {
        owned.start(&seed).await?;
        exercise(&seed, &mut owned, &mut report).await
    }))
    .catch_unwind()
    .await;
    let outcome = match attempt {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => Err("management acceptance exceeded its deadline".into()),
        Err(_) => Err("management acceptance panicked".into()),
    };
    let cleanup = owned.stop(&seed).await;
    report["passed"] = (outcome.is_ok() && cleanup.is_ok()).into();
    report["cleanup"] = cleanup
        .as_ref()
        .ok()
        .cloned()
        .unwrap_or_else(|| json!({"passed":false}));
    if let Err(error) = &outcome {
        report["failure"] = error.clone().into();
    }
    save(&seed.root.join("receipt.json"), &report)?;
    outcome?;
    cleanup?;
    Ok(())
}

async fn exercise(seed: &Seed, owned: &mut Owned, report: &mut Value) -> Result<()> {
    let host = Host::start(format!("{}-host", seed.nonce)).await?;
    let a = Guest::start(owned, &owned.accounts[0], host.port).await?;
    let b = Guest::start(owned, &owned.accounts[1], host.port).await?;
    let mut guests = [a, b];
    ensure(
        guests[0].ready["boot_id"] != guests[1].ready["boot_id"],
        "guest identities collided",
    )?;
    for (index, guest) in guests.iter_mut().enumerate() {
        helpers::connect(guest, seed, if index == 0 { "a" } else { "b" }).await?;
        let listed = helpers::call(
            guest,
            seed,
            "initial-rules",
            "list_local_services",
            json!({}),
        )
        .await?;
        ensure(
            listed == json!({"services": []}),
            "new account unexpectedly has local permissions",
        )?;
        helpers::stopped(owned, index).await?;
    }
    let page = Page::blank(&mut guests[0], seed, "a").await?;
    let url = format!(
        "http://localhost:{}/{}/management",
        host.port, guests[0].nonce
    );
    helpers::denied(&mut guests[0], seed, &page, "initial-denied", &url).await?;
    ensure(
        helpers::hits(&mut guests[0], "management").await? == 0,
        "denied request reached guest",
    )?;
    let granted = helpers::call(
        &mut guests[0],
        seed,
        "grant-guest",
        "set_local_service",
        json!({"target":"guest","port":host.port,"enabled":true}),
    )
    .await?;
    ensure(
        granted["instanceId"] == owned.accounts[0].id.to_string()
            && granted["enabled"] == true
            && granted["port"] == host.port,
        "MCP granted a different account or endpoint",
    )?;
    ensure(
        helpers::rules(owned, 1).await? == json!([]),
        "grant escaped its account",
    )?;
    page.navigate(&mut guests[0], seed, "guest-open", &url)
        .await?;
    let body = page
        .eval(
            &mut guests[0],
            seed,
            "guest-nonce",
            "return document.body.dataset.fixture;",
        )
        .await?;
    ensure(
        body == guests[0].nonce,
        "browser did not reach its own Linux server",
    )?;
    ensure(
        helpers::hits(&mut guests[0], "management").await? == 1,
        "guest request receipt missing",
    )?;
    let page_b = Page::blank(&mut guests[1], seed, "b").await?;
    let url_b = format!(
        "http://localhost:{}/{}/management",
        host.port, guests[1].nonce
    );
    helpers::denied(
        &mut guests[1],
        seed,
        &page_b,
        "other-account-denied",
        &url_b,
    )
    .await?;
    ensure(
        helpers::hits(&mut guests[1], "management").await? == 0,
        "other account inherited grant",
    )?;
    for (index, arguments) in [
        json!({"target":"guest","port":0,"enabled":true}),
        json!({"target":"guest","port":65536,"enabled":true}),
        json!({"target":"guest","port":host.port,"enabled":true,"instance":owned.accounts[1].id}),
        json!({"target":"guest","port":host.port,"enabled":true,"host":"10.98.0.2"}),
    ]
    .into_iter()
    .enumerate()
    {
        let response = helpers::raw(
            &mut guests[0],
            seed,
            &format!("bad-arguments-{index}"),
            "set_local_service",
            arguments,
        )
        .await?;
        helpers::failed(&response)?;
    }
    ensure(
        helpers::rules(owned, 1).await? == json!([]),
        "invalid call changed another account",
    )?;
    ensure(host.hits() == 0, "a host request escaped before any rule")?;
    helpers::call(
        &mut guests[0],
        seed,
        "grant-host",
        "set_local_service",
        json!({"target":"host","port":host.port,"enabled":true}),
    )
    .await?;
    page.navigate(&mut guests[0], seed, "host-open", &host.url())
        .await?;
    let body = page
        .eval(
            &mut guests[0],
            seed,
            "host-nonce",
            "return document.body.textContent;",
        )
        .await?;
    ensure(
        body.as_str().is_some_and(|body| body.trim() == host.nonce),
        "host response differs",
    )?;
    helpers::call(
        &mut guests[0],
        seed,
        "remove-host",
        "remove_local_service",
        json!({"target":"host","port":host.port}),
    )
    .await?;
    helpers::call(
        &mut guests[0],
        seed,
        "disable-guest",
        "set_local_service",
        json!({"target":"guest","port":host.port,"enabled":false}),
    )
    .await?;
    let before_hits = helpers::hits(&mut guests[0], "management").await?;
    helpers::denied(&mut guests[0], seed, &page, "disabled-guest-denied", &url).await?;
    ensure(
        helpers::hits(&mut guests[0], "management").await? == before_hits,
        "disabled request reached guest",
    )?;
    helpers::call(
        &mut guests[0],
        seed,
        "remove-guest",
        "remove_local_service",
        json!({"target":"guest","port":host.port}),
    )
    .await?;
    ensure(
        helpers::rules(owned, 0).await? == json!([]),
        "MCP removal left a rule behind",
    )?;
    report["management"] = json!({"tool_count":35,"real_guest_mcp":true,
        "metadata_without_browser_start":true,"guest_grant_and_navigation":true,
        "other_account_remained_denied":true,"malformed_requests_rejected":true,
        "host_navigation":true,
        "guest_disabled_before_request":true,"all_owned_rules_removed":true});
    Ok(())
}
