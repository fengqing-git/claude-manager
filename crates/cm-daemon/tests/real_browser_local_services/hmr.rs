use std::net::Ipv4Addr;
use std::time::Duration;

use cm_model::BrowserLocalServiceTarget;
use serde_json::{Value, json};
use tokio::net::TcpListener;

use super::config::{Result, Seed, ensure, save};
use super::daemon::Owned;
use super::exercise::permit;
use super::host::Host;
use super::mcp::{Page, tool};
use super::session::Guest;

const SNAPSHOT: &str = r#"
const end=Date.now()+15000;
while((!window.cmHmrSentinel||!document.querySelector('#value')?.textContent)&&Date.now()<end)await new Promise(ok=>setTimeout(ok,25));
if(document.body?.dataset.hmrFixture!==$NONCE)throw Error('HMR page nonce');
return {sentinel:window.cmHmrSentinel,updates:window.cmHmrUpdates,value:document.querySelector('#value')?.textContent};
"#;

async fn initial_diagnostics(seed: &Seed, guest: &mut Guest, page: &Page) {
    let mut results = Vec::new();
    for (step, name, arguments) in [
        (
            "hmr-initial-console",
            "list_console_messages",
            json!({"pageId":page.id,"pageSize":40,"includePreservedMessages":false,"includeStackTraces":false}),
        ),
        (
            "hmr-initial-network",
            "list_network_requests",
            json!({"pageId":page.id,"pageSize":80,"includePreservedRequests":false}),
        ),
    ] {
        let succeeded = tool(guest, seed, step, name, arguments).await.is_ok();
        results.push(json!({"tool":name,"succeeded":succeeded}));
    }
    let _ = save(
        &seed
            .root
            .join(format!("{}-hmr-initial-diagnostics.json", guest.nonce)),
        &json!({"diagnostic_only":true,"page_id":page.id,"results":results}),
    );
}

pub async fn run(
    seed: &Seed,
    owned: &Owned,
    host: &Host,
    guests: &mut [Guest; 2],
    pages: &[Page; 2],
    report: &mut Value,
) -> Result<()> {
    let reservation = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(|error| error.to_string())?;
    let port = reservation
        .local_addr()
        .map_err(|error| error.to_string())?
        .port();
    ensure(port != host.port, "HMR reserved the HTTP fixture port")?;
    let mut before = Vec::new();
    for index in 0..2 {
        guests[index].send(json!({"op":"hmr-install","size":seed.hmr_archive.bytes,"sha256":seed.hmr_archive.sha256,"port":port})).await?;
        guests[index].transfer(&seed.hmr_archive.path).await?;
        let installed = guests[index]
            .line("hmr-ready", Duration::from_secs(120))
            .await?;
        ensure(
            installed["child"]["nonce"] == guests[index].nonce
                && installed["child"]["port"] == port
                && installed["child"]["node"] == "22.23.4"
                && installed["child"]["vite"] == "8.3.1"
                && installed["archive_sha256"] == seed.hmr_archive.sha256,
            "offline HMR child identity differs",
        )?;
        save(
            &seed.root.join(format!("hmr-{index}-install.json")),
            &installed,
        )?;
        permit(owned, index, BrowserLocalServiceTarget::Guest, port, true).await?;
        let url = format!("http://localhost:{port}/{}/", guests[index].nonce);
        pages[index]
            .navigate(&mut guests[index], seed, "hmr-navigation", &url)
            .await?;
        let source = SNAPSHOT.replace(
            "$NONCE",
            &serde_json::to_string(&guests[index].nonce).map_err(|error| error.to_string())?,
        );
        let initial = pages[index]
            .eval(&mut guests[index], seed, "hmr-before-update", &source)
            .await?;
        let initialized = initial["value"] == format!("initial:{}", guests[index].nonce)
            && initial["updates"] == 0
            && initial["sentinel"]
                .as_str()
                .is_some_and(|value| value.len() == 36);
        if !initialized {
            initial_diagnostics(seed, &mut guests[index], &pages[index]).await;
        }
        ensure(initialized, "initial real HMR module did not load")?;
        before.push(initial);
    }
    guests[0]
        .command(json!({"op":"hmr-update"}), "hmr-updated")
        .await?;
    let source = format!(
        r#"
      const nonce={};const end=Date.now()+15000;
      while(document.querySelector('#value')?.textContent!=='updated:'+nonce&&Date.now()<end)await new Promise(ok=>setTimeout(ok,25));
      return {{sentinel:window.cmHmrSentinel,updates:window.cmHmrUpdates,value:document.querySelector('#value')?.textContent}};
    "#,
        serde_json::to_string(&guests[0].nonce).map_err(|error| error.to_string())?
    );
    let updated = pages[0]
        .eval(&mut guests[0], seed, "hmr-after-module-update", &source)
        .await?;
    ensure(
        updated["sentinel"] == before[0]["sentinel"]
            && updated["updates"].as_u64().is_some_and(|count| count >= 1)
            && updated["value"] == format!("updated:{}", guests[0].nonce),
        "HMR failed or silently performed a full page reload",
    )?;
    let source = SNAPSHOT.replace(
        "$NONCE",
        &serde_json::to_string(&guests[1].nonce).map_err(|error| error.to_string())?,
    );
    let other = pages[1]
        .eval(&mut guests[1], seed, "hmr-other-account-unchanged", &source)
        .await?;
    ensure(
        other == before[1],
        "guest A's HMR changed guest B's module or page",
    )?;
    let host_source = format!(
        "return await fetch({},{{cache:'no-store'}}).then(response=>response.text());",
        serde_json::to_string(&host.url()).map_err(|error| error.to_string())?
    );
    ensure(
        pages[1]
            .eval(&mut guests[1], seed, "hmr-host-unchanged", &host_source)
            .await?
            == host.nonce,
        "HMR changed the host service namespace",
    )?;
    for index in 0..2 {
        pages[index]
            .close(&mut guests[index], seed, "hmr-owned-page-close")
            .await?;
        guests[index]
            .command(json!({"op":"hmr-stop"}), "hmr-stopped")
            .await?;
        permit(owned, index, BrowserLocalServiceTarget::Guest, port, false).await?;
    }
    drop(reservation);
    report["hmr"] = json!({"passed":true,"vite":"8.3.1","node":"22.23.4","same_guest_port":port,
        "archive_sha256":seed.hmr_archive.sha256,"before":before,"updated":updated,
        "other_guest_unchanged":other,"full_page_reload":false,"host_service_unchanged":true});
    save(&seed.root.join("receipt.json"), report)
}
