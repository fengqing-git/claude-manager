use super::super::runtime_cdp::Cdp;
use super::Result;
use super::protocol::{Config, document, ensure};
use cm_model::InstanceId;
use cm_platform::browser_process::observe_browser_sandbox;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::io;

pub(super) async fn sandbox(cdp: &mut Cdp, config: &Config) -> Result<Value> {
    let mut attempts = Vec::new();
    for _ in 0..100 {
        let mut observed = inspect_sandbox(cdp, config).await?;
        if validate_sandbox(&observed).is_ok() {
            observed["startup_observations"] = json!(attempts);
            return Ok(observed);
        }
        attempts.push(observed);
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let mut last = attempts.pop().ok_or("missing sandbox observations")?;
    last["startup_observations"] = json!(attempts);
    Ok(last)
}

async fn inspect_sandbox(cdp: &mut Cdp, config: &Config) -> Result<Value> {
    let processes = cdp
        .call("SystemInfo.getProcessInfo", json!({}), None)
        .await?;
    let mut rows = Vec::new();
    let mut roles = BTreeSet::new();
    for process in processes["processInfo"]
        .as_array()
        .ok_or_else(|| io::Error::other("missing process information"))?
    {
        let kind = process["type"]
            .as_str()
            .ok_or_else(|| io::Error::other("missing process role"))?
            .to_lowercase();
        let role = if kind.contains(".mojom.") {
            "utility"
        } else {
            &kind
        };
        let pid = u32::try_from(
            process["id"]
                .as_u64()
                .ok_or_else(|| io::Error::other("missing process PID"))?,
        )?;
        let policy = observe_browser_sandbox(pid, &config.canary)?;
        rows.push(json!({"pid":pid,"role":role,"type":kind,"policy":policy}));
        roles.insert(role.to_owned());
    }
    Ok(json!({"processes":rows,"roles":roles}))
}

pub(super) fn validate_sandbox(value: &Value) -> Result<()> {
    let rows = value["processes"]
        .as_array()
        .ok_or_else(|| io::Error::other("missing sandbox observations"))?;
    let roles: BTreeSet<_> = rows.iter().filter_map(|row| row["role"].as_str()).collect();
    ensure(
        ["browser", "renderer", "gpu", "utility"]
            .iter()
            .all(|role| roles.contains(role)),
        "Main, renderer, GPU and utility must all be observed",
    )?;
    for row in rows {
        ensure(
            row["policy"]["sandboxed"] == true
                && row["policy"]["unfiltered_network_outbound_denied"] == true,
            "every real Core process must declare a default outbound deny policy",
        )?;
        match row["role"].as_str() {
            Some("browser") => ensure(
                row["policy"]["unrelated_file_write_denied"] == false,
                "Main must be the positive control for the existing writable canary",
            )?,
            Some("renderer" | "gpu") => ensure(
                row["policy"]["unrelated_file_write_denied"] == true,
                "renderer/GPU require the native file sandbox in addition to network denial",
            )?,
            _ => {}
        }
    }
    Ok(())
}

pub(super) async fn fresh(
    cdp: &mut Cdp,
    session: &str,
    config: &Config,
    nonce: &str,
) -> Result<Value> {
    let url = serde_json::to_string(&format!("{}/?cm_fresh={nonce}", config.origin))?;
    Ok(cdp.evaluate(session, &format!("(async()=>{{try{{const r=await fetch({url},{{cache:'no-store',signal:AbortSignal.timeout(6000)}});return {{ok:r.ok,contains_marker:(await r.text()).includes('Example Domain'),status:r.status}};}}catch(e){{return {{ok:false,error:e.name}};}}}})()" )).await?)
}

pub(super) async fn fault_cycle(
    cdp: &mut Cdp,
    session: &str,
    config: &Config,
    owner: &str,
    account: InstanceId,
    phase: u8,
) -> Result<Value> {
    let on = format!("{owner}on");
    ensure(
        fresh(cdp, session, config, &on).await?
            == json!({"ok":true,"contains_marker":true,"status":200}),
        "fresh request did not reach the real HTTPS origin",
    )?;
    let before = config
        .rpc(json!({"op":"proxy","account":account,"enabled":false}))
        .await?;
    let off = config.begin_route(account, phase, "disabled").await?;
    let failed = fresh(cdp, session, config, &off).await?;
    let turn = cdp.evaluate(session, &config.turn_expression).await?;
    config
        .observe(
            account,
            phase,
            "network",
            &json!({"step":"proxy_off_turn","turn":turn}),
        )
        .await?;
    let canary = config.rpc(json!({"op":"canary"})).await?;
    let stopped = config
        .rpc(json!({"op":"snapshot","account":account}))
        .await?;
    config
        .observe(
            account,
            phase,
            "network",
            &json!({"step":"proxy_off","snapshot":stopped,"fetch":failed}),
        )
        .await?;
    let disabled_route = config.finish_route(&off, failed.clone()).await?;
    ensure(
        failed["ok"] == false,
        "request succeeded while the controlled proxy was disconnected",
    )?;
    let restored_token = config.begin_route(account, phase, "restored").await?;
    config
        .rpc(json!({"op":"proxy","account":account,"enabled":true}))
        .await?;
    let mut recovered = false;
    let mut restored_fetch = Value::Null;
    for attempt in 0..3 {
        let restored = format!("{restored_token}{attempt}");
        let value = fresh(cdp, session, config, &restored).await?;
        config
            .observe(
                account,
                phase,
                "network",
                &json!({"step":"proxy_restored","attempt":attempt,"fetch":value}),
            )
            .await?;
        restored_fetch = value.clone();
        if value == json!({"ok":true,"contains_marker":true,"status":200}) {
            recovered = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
    let restored_route = config.finish_route(&restored_token, restored_fetch).await?;
    ensure(recovered, "fresh request did not recover through the proxy")?;
    let after = config
        .rpc(json!({"op":"snapshot","account":account}))
        .await?;
    ensure(
        after["proxy"]["tcp_443_streams"].as_u64().unwrap_or(0)
            > before["proxy"]["tcp_443_streams"].as_u64().unwrap_or(0),
        "restoration did not establish a real new proxy TLS tunnel",
    )?;
    Ok(
        json!({"before":before,"stopped":stopped,"after":after,"failed_fetch":failed,"restored":true,
            "disabled_route":disabled_route,"restored_route":restored_route,"disabled_turn_canary":canary}),
    )
}

pub(super) async fn private_destination(
    cdp: &mut Cdp,
    session: &str,
    config: &Config,
    back: &str,
    account: InstanceId,
    phase: u8,
) -> Result<Value> {
    let result = cdp
        .call(
            "Page.navigate",
            json!({"url":format!("{}/gate/private-denied", config.local_origin)}),
            Some(session),
        )
        .await?;
    config
        .observe(
            account,
            phase,
            "network",
            &json!({"step":"private_destination","navigation":result}),
        )
        .await?;
    ensure(
        result["errorText"]
            .as_str()
            .is_some_and(|text| !text.is_empty()),
        "private destination unexpectedly loaded",
    )?;
    let snapshot = config.rpc(json!({"op":"snapshot"})).await?;
    ensure(
        snapshot["origin_requests"]
            .as_array()
            .is_some_and(Vec::is_empty),
        "private origin received a browser request",
    )?;
    cdp.call("Page.navigate", json!({"url":back}), Some(session))
        .await?;
    document(cdp, session, back).await?;
    Ok(json!({"navigation":result,"origin_received_requests":false}))
}

pub(super) async fn tls(
    cdp: &mut Cdp,
    session: &str,
    config: &Config,
    back: &str,
    owner: &str,
    account: InstanceId,
    phase: u8,
) -> Result<Value> {
    cdp.call(
        "Network.setCacheDisabled",
        json!({"cacheDisabled":true}),
        Some(session),
    )
    .await?;
    let url = format!("https://example.com/?cm_acceptance={owner}");
    let positive = cdp
        .call("Page.navigate", json!({"url":url}), Some(session))
        .await?;
    config
        .observe(
            account,
            phase,
            "tls",
            &json!({"step":"valid_certificate","navigation":positive}),
        )
        .await?;
    ensure(
        positive["errorText"].is_null(),
        "real HTTPS navigation failed",
    )?;
    let page = document(cdp, session, &url).await?;
    ensure(
        page["secure"] == true && page["title"] == "Example Domain",
        "real HTTPS page did not validate",
    )?;
    let mut negative = Value::Null;
    let mut attempts = Vec::new();
    for attempt in 0..3 {
        negative = cdp
            .call(
                "Page.navigate",
                json!({"url":"https://expired.badssl.com/"}),
                Some(session),
            )
            .await?;
        config
            .observe(
                account,
                phase,
                "tls",
                &json!({"step":"invalid_certificate","attempt":attempt,"navigation":negative}),
            )
            .await?;
        attempts.push(negative.clone());
        if !retryable_tls_transport_failure(&negative) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
    ensure(
        negative["errorText"]
            .as_str()
            .is_some_and(|text| text.contains("CERT")),
        "invalid certificate was not explicitly rejected by Chromium",
    )?;
    cdp.call("Page.navigate", json!({"url":back}), Some(session))
        .await?;
    document(cdp, session, back).await?;
    Ok(json!({"positive":page,"negative":negative,"negative_attempts":attempts}))
}

fn retryable_tls_transport_failure(navigation: &Value) -> bool {
    navigation["errorText"].as_str().is_some_and(|value| {
        matches!(
            value,
            "net::ERR_CONNECTION_CLOSED"
                | "net::ERR_CONNECTION_RESET"
                | "net::ERR_CONNECTION_TIMED_OUT"
                | "net::ERR_TIMED_OUT"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn certificate_rejection_and_success_cannot_be_retried_as_transport_failures() {
        assert!(retryable_tls_transport_failure(
            &json!({"errorText":"net::ERR_CONNECTION_CLOSED"})
        ));
        for value in [
            json!({"errorText":"net::ERR_CERT_DATE_INVALID"}),
            json!({"loaderId":"successful-navigation"}),
            json!({"errorText":""}),
            json!({"errorText":"net::ERR_BLOCKED_BY_CLIENT"}),
        ] {
            assert!(!retryable_tls_transport_failure(&value));
        }
    }
}
