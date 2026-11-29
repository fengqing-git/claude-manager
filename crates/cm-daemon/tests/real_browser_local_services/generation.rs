use std::time::Duration;

use cm_model::BrowserLocalServiceTarget;
use cm_proto::{BrowserState, InstanceState, InstanceTarget, StartInstance, StopInstance, method};
use serde_json::{Value, json};

use super::config::{Result, Seed, action, api, ensure, save};
use super::daemon::Owned;
use super::exercise::{context, permit, script};
use super::host::Host;
use super::mcp::Page;
use super::session::Guest;

pub async fn run(
    seed: &Seed,
    owned: &Owned,
    host: &Host,
    guests: &mut [Guest; 2],
    _closed_pages: &[Page; 2],
    report: &mut Value,
) -> Result<()> {
    action(&seed.root, "generation.start", "begin")?;
    // The public lifecycle intentionally closes the old browser before changing the VM.
    let old_boot = guests[0].ready["boot_id"].clone();
    let other_boot = guests[1].ready["boot_id"].clone();
    let second = Page::blank(&mut guests[1], seed, "generation-b").await?;
    let b_context = context(&guests[1], host);
    second
        .navigate(
            &mut guests[1],
            seed,
            "generation-b-before",
            b_context["base"].as_str().ok_or("missing B URL")?,
        )
        .await?;
    ensure(
        script(seed, &mut guests[1], &second, "socket", &b_context).await? == true,
        "other-account socket could not be held",
    )?;
    let old = guests[0].command(json!({"op":"stats"}), "stats").await?;
    ensure(
        old["server"]["nonce"] == guests[0].nonce,
        "old guest controller identity differs",
    )?;
    action(&seed.root, "instance.stop.a.generation", "begin")?;
    let stopped = api(
        &seed.root,
        "instance.stop.a.generation",
        tokio::time::timeout(
            Duration::from_secs(120),
            owned.client()?.call::<method::InstanceStop>(StopInstance {
                instance: owned.accounts[0].id.to_string(),
                force: false,
            }),
        )
        .await
        .map_err(|_| "instance.stop.a.generation: timeout")?,
    )?;
    ensure(
        stopped.state == InstanceState::Stopped && stopped.sessions == 0,
        "old VM did not stop normally",
    )?;
    action(&seed.root, "browser.status.a.generation", "begin")?;
    let browser = api(
        &seed.root,
        "browser.status.a.generation",
        owned
            .client()?
            .call::<method::BrowserStatusGet>(InstanceTarget {
                instance: owned.accounts[0].id.to_string(),
            })
            .await,
    )?;
    ensure(
        browser.state == BrowserState::Stopped,
        "old browser survived public VM shutdown",
    )?;
    guests[0].expect_shutdown().await?;
    let old_receipt = json!({"boot_id":old_boot,"old_session_eof":true,"old_browser_stopped":true,
        "surface":"public InstanceStop closes browser before VM generation changes",
        "old_live_core_direct_generation_race":"not_exercised_by_public_api"});
    save(&seed.root.join("generation-old-stopped.json"), &old_receipt)?;
    action(&seed.root, "instance.start.a.generation", "begin")?;
    let started = api(
        &seed.root,
        "instance.start.a.generation",
        tokio::time::timeout(
            Duration::from_secs(180),
            owned
                .client()?
                .call::<method::InstanceStart>(StartInstance {
                    instance: owned.accounts[0].id.to_string(),
                    wait: true,
                }),
        )
        .await
        .map_err(|_| "instance.start.a.generation: timeout")?,
    )?;
    ensure(
        started.state == InstanceState::Running,
        "new private VM generation did not run",
    )?;
    let replacement = Guest::start(owned, &owned.accounts[0], host.port).await?;
    ensure(
        replacement.ready["boot_id"] != old_boot && replacement.ready["nonce"] == guests[0].nonce,
        "restarted account did not get a new boot identity",
    )?;
    guests[0] = replacement;
    let first = Page::start(&mut guests[0], seed, "generation-new").await?;
    ensure(
        script(seed, &mut guests[1], &second, "socketAlive", &b_context).await? == true,
        "VM A restart interrupted B's existing socket",
    )?;
    action(&seed.root, "instance.get.b.generation", "begin")?;
    let other_status = api(
        &seed.root,
        "instance.get.b.generation",
        owned
            .client()?
            .call::<method::InstanceGet>(InstanceTarget {
                instance: owned.accounts[1].id.to_string(),
            })
            .await,
    )?;
    ensure(
        other_status.status.state == InstanceState::Running
            && guests[1].ready["boot_id"] == other_boot,
        "VM A restart changed B's runtime",
    )?;
    let pages = [first, second];
    for index in 0..2 {
        let context = context(&guests[index], host);
        let base = context["base"].as_str().ok_or("guest base URL missing")?;
        pages[index]
            .navigate(&mut guests[index], seed, "generation-new-loopback", base)
            .await?;
        ensure(
            script(seed, &mut guests[index], &pages[index], "basic", &context).await? == true,
            "current generation routing failed",
        )?;
        ensure(
            script(seed, &mut guests[index], &pages[index], "cleanup", &context).await? == true,
            "owned cache/SW cleanup failed",
        )?;
        pages[index]
            .close(&mut guests[index], seed, "generation-owned-page-close")
            .await?;
        guests[index]
            .stop(
                seed,
                if index == 0 {
                    "generation-a"
                } else {
                    "generation-b"
                },
            )
            .await?;
        permit(
            owned,
            index,
            BrowserLocalServiceTarget::Guest,
            host.port,
            false,
        )
        .await?;
    }
    report["generation"] = json!({"passed":true,"old":old_receipt,"new_boot_id":guests[0].ready["boot_id"],
        "other_account_remained_running":true,"other_account_existing_ws_survived":true,"other_boot_id":other_boot,"fixed_loopback_reconnected":true,
        "direct_open_tcp_for_generation_old_handle":"separate_lower_layer_regression"});
    save(&seed.root.join("receipt.json"), report)
}
