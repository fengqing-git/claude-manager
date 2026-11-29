use std::panic::AssertUnwindSafe;
use std::time::Duration;

use cm_model::BrowserLocalServiceTarget;
use cm_proto::{InstanceTarget, SetBrowserLocalService, method};
use futures::FutureExt;
use serde_json::{Value, json};

use super::config::{Result, Seed, action, api, ensure, save};
use super::daemon::Owned;
use super::host::Host;
use super::mcp::Page;
use super::session::Guest;

pub async fn permit(
    owned: &Owned,
    index: usize,
    target: BrowserLocalServiceTarget,
    port: u16,
    enabled: bool,
) -> Result<()> {
    let root = owned
        .paths
        .data_dir()
        .parent()
        .ok_or("fixture root missing")?;
    let name = format!(
        "local-services.{}.{}.{}",
        if index == 0 { "a" } else { "b" },
        match target {
            BrowserLocalServiceTarget::Guest => "guest",
            BrowserLocalServiceTarget::Host => "host",
        },
        if enabled { "enable" } else { "disable" }
    );
    action(root, &name, "begin")?;
    let permission = api(
        root,
        &name,
        tokio::time::timeout(
            Duration::from_secs(20),
            owned
                .client()?
                .call::<method::BrowserLocalServiceSet>(SetBrowserLocalService {
                    instance: owned.accounts[index].id.to_string(),
                    target,
                    port,
                    enabled,
                }),
        )
        .await
        .map_err(|_| format!("{name}: timeout"))?,
    )?;
    ensure(
        permission.target == target
            && permission.port == port
            && permission.enabled == enabled
            && permission.instance_id == owned.accounts[index].id,
        "permission RPC returned a different rule",
    )
}

pub fn context(guest: &Guest, host: &Host) -> Value {
    json!({"nonce":guest.nonce,"base":format!("http://localhost:{}/{}/",host.port,guest.nonce),
        "host":host.url(),"hostNonce":host.nonce})
}

pub async fn script(
    seed: &Seed,
    guest: &mut Guest,
    page: &Page,
    stage: &str,
    context: &Value,
) -> Result<Value> {
    let source = format!(
        "const cases={}; return await cases[{}]({});",
        include_str!("browser_cases.mjs"),
        serde_json::to_string(stage).map_err(|error| error.to_string())?,
        context
    );
    page.eval(guest, seed, stage, &source).await
}

async fn exact_true(
    seed: &Seed,
    guest: &mut Guest,
    page: &Page,
    stage: &str,
    context: &Value,
) -> Result<()> {
    ensure(
        script(seed, guest, page, stage, context).await? == true,
        "browser case did not return exact true",
    )
}

pub async fn run(seed: &Seed, owned: &mut Owned, report: &mut Value) -> Result<()> {
    action(&seed.root, "exercise.start", "begin")?;
    let host = Host::start(format!("{}-h", seed.nonce)).await?;
    action(&seed.root, "guest.server.a", "begin")?;
    let a = Guest::start(owned, &owned.accounts[0], host.port).await?;
    action(&seed.root, "guest.server.a", "ok")?;
    action(&seed.root, "guest.server.b", "begin")?;
    let b = Guest::start(owned, &owned.accounts[1], host.port).await?;
    action(&seed.root, "guest.server.b", "ok")?;
    let mut guests = [a, b];
    let result = AssertUnwindSafe(run_cases(seed, owned, &host, &mut guests, report))
        .catch_unwind()
        .await
        .unwrap_or_else(|_| Err("guest browser cases panicked".into()));
    let mut final_stats = Vec::new();
    for guest in &mut guests {
        let result = tokio::time::timeout(
            Duration::from_secs(5),
            guest.command(json!({"op":"stats"}), "stats"),
        )
        .await;
        final_stats.push(match result {
            Ok(Ok(value)) => json!({"nonce":guest.nonce,"available":true,"server":value["server"]}),
            Ok(Err(_)) => {
                json!({"nonce":guest.nonce,"available":false,"code":"controller_unavailable"})
            }
            Err(_) => json!({"nonce":guest.nonce,"available":false,"code":"stats_timeout"}),
        });
    }
    report["guest_servers_after_exercise"] = json!(final_stats);
    save(&seed.root.join("receipt.json"), report)?;
    result
}

async fn run_cases(
    seed: &Seed,
    owned: &mut Owned,
    host: &Host,
    guests: &mut [Guest; 2],
    report: &mut Value,
) -> Result<()> {
    report["guest_servers"] = json!([guests[0].ready, guests[1].ready]);
    ensure(
        guests[0].ready["boot_id"] != guests[1].ready["boot_id"],
        "two accounts resolved to the same guest",
    )?;
    save(&seed.root.join("receipt.json"), report)?;
    for index in 0..2 {
        permit(
            owned,
            index,
            BrowserLocalServiceTarget::Guest,
            host.port,
            true,
        )
        .await?;
    }
    permit(owned, 0, BrowserLocalServiceTarget::Host, host.port, true).await?;
    let first = Page::start(&mut guests[0], seed, "first").await?;
    let second = Page::start(&mut guests[1], seed, "first").await?;
    let pages = [first, second];
    let contexts = [context(&guests[0], host), context(&guests[1], host)];
    for index in 0..2 {
        let base = contexts[index]["base"]
            .as_str()
            .ok_or("missing loopback URL")?;
        pages[index]
            .navigate(&mut guests[index], seed, "guest-localhost", base)
            .await?;
        let identity = pages[index]
            .eval(
                &mut guests[index],
                seed,
                "guest-localhost-identity",
                "return document.body.dataset.fixture;",
            )
            .await?;
        ensure(
            identity == guests[index].nonce,
            "localhost reached another account or the host",
        )?;
        let numeric = base.replacen("localhost", "127.0.0.1", 1);
        pages[index]
            .navigate(&mut guests[index], seed, "guest-ipv4", &numeric)
            .await?;
        let identity = pages[index]
            .eval(
                &mut guests[index],
                seed,
                "guest-ipv4-identity",
                "return document.body.dataset.fixture;",
            )
            .await?;
        ensure(
            identity == guests[index].nonce,
            "fixed IPv4 guest route reached another namespace",
        )?;
        pages[index]
            .navigate(&mut guests[index], seed, "guest-original-origin", base)
            .await?;
    }
    let before = host.hits();
    exact_true(seed, &mut guests[1], &pages[1], "hostDenied", &contexts[1]).await?;
    ensure(host.hits() == before, "ungranted account reached host TCP")?;
    permit(owned, 1, BrowserLocalServiceTarget::Host, host.port, true).await?;
    for index in 0..2 {
        exact_true(
            seed,
            &mut guests[index],
            &pages[index],
            "basic",
            &contexts[index],
        )
        .await?;
        exact_true(
            seed,
            &mut guests[index],
            &pages[index],
            "socket",
            &contexts[index],
        )
        .await?;
    }
    exact_true(seed, &mut guests[0], &pages[0], "warm", &contexts[0]).await?;
    let before = guests[0].command(json!({"op":"stats"}), "stats").await?;
    exact_true(seed, &mut guests[0], &pages[0], "holdBodies", &contexts[0]).await?;
    let after = guests[0].command(json!({"op":"stats"}), "stats").await?;
    ensure(
        before["server"]["hits"]["body-large"]
            .as_u64()
            .is_some_and(|count| count >= 1)
            && before["server"]["hits"]["body-large"] == after["server"]["hits"]["body-large"],
        "HTTP cache test contacted its real guest server or was never warmed",
    )?;
    let worker_boot = script(seed, &mut guests[0], &pages[0], "register", &contexts[0]).await?;
    ensure(
        worker_boot.as_str().is_some_and(|value| value.len() == 36),
        "SW global boot identity missing",
    )?;
    exact_true(seed, &mut guests[0], &pages[0], "holdEvents", &contexts[0]).await?;
    permit(owned, 0, BrowserLocalServiceTarget::Guest, host.port, false).await?;
    permit(owned, 0, BrowserLocalServiceTarget::Guest, host.port, true).await?;
    exact_true(
        seed,
        &mut guests[0],
        &pages[0],
        "afterReenable",
        &contexts[0],
    )
    .await?;
    exact_true(seed, &mut guests[1], &pages[1], "socketAlive", &contexts[1]).await?;
    permit(owned, 0, BrowserLocalServiceTarget::Guest, host.port, false).await?;
    let before = guests[0].command(json!({"op":"stats"}), "stats").await?;
    exact_true(seed, &mut guests[0], &pages[0], "revoked", &contexts[0]).await?;
    let after = guests[0].command(json!({"op":"stats"}), "stats").await?;
    ensure(
        before["server"]["hits"] == after["server"]["hits"]
            && before["server"]["connections"] == after["server"]["connections"],
        "revoked request reached the guest server",
    )?;
    exact_true(seed, &mut guests[1], &pages[1], "basic", &contexts[1]).await?;
    exact_true(seed, &mut guests[1], &pages[1], "socketAlive", &contexts[1]).await?;
    permit(owned, 0, BrowserLocalServiceTarget::Guest, host.port, true).await?;
    pages[0]
        .close(&mut guests[0], seed, "before-sw-cold-close")
        .await?;
    guests[0]
        .command(json!({"op":"disconnect"}), "disconnected")
        .await?;
    action(&seed.root, "browser.close.a.cold", "begin")?;
    api(
        &seed.root,
        "browser.close.a.cold",
        owned
            .client()?
            .call::<method::BrowserClose>(InstanceTarget {
                instance: owned.accounts[0].id.to_string(),
            })
            .await,
    )?;
    guests[0]
        .command(json!({"op":"offline","enabled":true}), "offline")
        .await?;
    let cold = Page::start(&mut guests[0], seed, "cold").await?;
    cold.navigate(
        &mut guests[0],
        seed,
        "cold-sw-offline",
        &format!(
            "{}offline",
            contexts[0]["base"].as_str().ok_or("missing base")?
        ),
    )
    .await?;
    let mut cold_context = contexts[0].clone();
    cold_context["oldWorkerBoot"] = worker_boot;
    let restarted_boot = script(seed, &mut guests[0], &cold, "cold", &cold_context).await?;
    guests[0]
        .command(json!({"op":"offline","enabled":false}), "offline")
        .await?;
    exact_true(seed, &mut guests[0], &cold, "unregister", &contexts[0]).await?;
    cold.navigate(
        &mut guests[0],
        seed,
        "after-unregister",
        &format!(
            "{}uncontrolled",
            contexts[0]["base"].as_str().ok_or("missing base")?
        ),
    )
    .await?;
    exact_true(seed, &mut guests[0], &cold, "uncontrolled", &contexts[0]).await?;
    report["loopback_sw_cache"] = json!({"three_namespaces_same_port":host.port,"ipv4_only_guest_servers":true,
        "guest_a_and_b_distinct_boot_ids":true,"host_denied_before_tcp":true,"real_guest_mcp_tools":35,
        "old_pending_sw_and_clone_tee_bodies_rejected_after_reenable":true,"other_account_http_ws_survived":true,
        "real_http_cache_hit_without_server_request":true,"cold_sw_global_boot":restarted_boot,"uncontrolled_after_unregister":true});
    save(&seed.root.join("receipt.json"), report)?;
    let pages = [
        cold,
        pages
            .into_iter()
            .nth(1)
            .ok_or("second fixture page missing")?,
    ];
    super::hmr::run(seed, owned, host, guests, &pages, report).await?;
    super::generation::run(seed, owned, host, guests, &pages, report).await?;
    for index in 0..2 {
        permit(
            owned,
            index,
            BrowserLocalServiceTarget::Guest,
            host.port,
            false,
        )
        .await?;
        permit(
            owned,
            index,
            BrowserLocalServiceTarget::Host,
            host.port,
            false,
        )
        .await?;
    }
    Ok(())
}
