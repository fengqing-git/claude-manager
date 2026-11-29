//! Additional real contexts for the ignored, private native acceptance fixture.

use super::super::runtime_cdp::Cdp;
use super::Result;
use super::protocol::{Config, ensure};
use cm_model::InstanceId;
use serde_json::{Value, json};
use std::time::Duration;

#[path = "acceptance_test_fingerprint_assets.rs"]
mod assets;
#[path = "acceptance_test_fingerprint_attest.rs"]
mod attest;
#[path = "acceptance_test_fingerprint_captured.rs"]
mod captured;
#[path = "acceptance_test_fingerprint_fetch.rs"]
mod fetch;
#[path = "acceptance_test_fingerprint_foreground.rs"]
mod foreground;
#[path = "acceptance_test_fingerprint_foreground_resize.rs"]
mod foreground_resize;
#[path = "acceptance_test_fingerprint_frame_proof.rs"]
mod frame_proof;
#[path = "acceptance_test_fingerprint_input.rs"]
mod input;
#[path = "acceptance_test_fingerprint_media.rs"]
mod media;
#[path = "acceptance_test_fingerprint_media_assets.rs"]
mod media_assets;
#[path = "acceptance_test_fingerprint_media_frame.rs"]
mod media_frame;
#[path = "acceptance_test_fingerprint_oop.rs"]
mod oop;
#[path = "acceptance_test_fingerprint_probe.rs"]
mod probe_eval;
#[path = "acceptance_test_fingerprint_service.rs"]
mod service;
#[path = "acceptance_test_fingerprint_transfer.rs"]
mod transfer;
#[path = "acceptance_test_fingerprint_transfer_assets.rs"]
mod transfer_assets;

pub(super) async fn probe(cdp: &mut Cdp, config: &Config, session: &str) -> Result<Value> {
    probe_eval::run(cdp, config, session).await
}

pub(super) async fn captured_document(
    cdp: &mut Cdp,
    config: &Config,
    account: InstanceId,
    phase: u8,
    session: &str,
    target: &str,
    policies: &Value,
) -> Result<()> {
    captured::run(cdp, config, account, phase, session, target, policies).await
}

async fn context(
    config: &Config,
    account: InstanceId,
    phase: u8,
    name: &str,
    value: Value,
) -> Result<()> {
    let result = config
        .rpc(
            json!({"op":"fingerprint_context","account":account,"phase":phase,
        "context":name,"value":value}),
        )
        .await?;
    ensure(
        result["saved"] == true,
        "native fingerprint context was not retained",
    )?;
    if matches!(
        name,
        "attestation"
            | "permissions"
            | "serviceWorkerProof"
            | "oopProof"
            | "fontProof"
            | "capturedProof"
    ) {
        ensure(
            result["verified"] == true,
            "native fingerprint proof was not accepted",
        )?;
    }
    Ok(())
}

async fn permissions(
    cdp: &mut Cdp,
    session: &str,
    modes: assets::Modes,
) -> Result<(Value, Vec<&'static str>)> {
    let mut names = Vec::new();
    if modes.fonts {
        names.push("local-fonts");
    }
    if modes.media {
        names.extend(["camera", "microphone"]);
    }
    for name in &names {
        cdp.call(
            "Browser.setPermission",
            json!({"permission":{"name":name},"setting":"granted",
            "origin":"https://example.com","embeddedOrigin":"https://example.com"}),
            None,
        )
        .await?;
    }
    let expression = format!(
        r#"(async()=>{{const names={};const queries={{}};
      for(const name of names)queries[name]=(await navigator.permissions.query({{name}})).state;
      return {{queries,userActivation:!!navigator.userActivation?.hasBeenActive,
        documentVisible:document.visibilityState==='visible'}};}})()"#,
        serde_json::to_string(&names)?
    );
    let value = cdp
        .call(
            "Runtime.evaluate",
            json!({"expression":expression,"awaitPromise":true,
        "returnByValue":true,"userGesture":true}),
            Some(session),
        )
        .await?;
    ensure(
        value["exceptionDetails"].is_null(),
        "native permission query failed",
    )?;
    let queries = &value["result"]["value"]["queries"];
    ensure(
        names.iter().all(|name| queries[*name] == "granted"),
        "actual browser permission state differs",
    )?;
    let settings = names
        .iter()
        .map(|name| ((*name).to_owned(), json!("granted")))
        .collect::<serde_json::Map<_, _>>();
    Ok((
        json!({"version":1,"origin":"https://example.com","settings":settings,"queries":queries,
        "speechUserGesture":true,"userActivation":value["result"]["value"]["userActivation"],
        "documentVisible":value["result"]["value"]["documentVisible"]}),
        names,
    ))
}

pub(super) async fn run(
    cdp: &mut Cdp,
    config: &Config,
    account: InstanceId,
    phase: u8,
    session: &str,
    target: &str,
    policies: &Value,
) -> Result<()> {
    let output = config.output.clone();
    let Some(assets) = tokio::task::spawn_blocking(move || assets::load(&output)).await?? else {
        return Ok(());
    };
    let nonce = InstanceId::generate().as_uuid().simple().to_string();
    let prefix = format!("https://example.com/__cm_fingerprint/{nonce}/");
    let font_url = format!("{prefix}font.woff");
    let mut service_options = json!({"context":"serviceWorker","speak":false});
    let mut active_options = json!({"context":"document","localFonts":assets.modes.fonts,
        "localFontBlob":assets.modes.fonts,"speak":assets.modes.speech,"fakeMediaAttested":assets.modes.media});
    let mut rules = Vec::new();
    if assets.modes.fonts
        && let Some(font) = &assets.font
    {
        service_options["fontUrl"] = json!(font_url);
        active_options["fontUrl"] = json!(font_url);
        rules.push(fetch::Rule::new(
            font_url.clone(),
            "font/woff",
            font.clone(),
            4,
        ));
    }
    let service_body = service::script(&assets, &service_options)?;
    rules.push(fetch::Rule::new(
        format!("{prefix}worker.js"),
        "application/javascript",
        service_body.clone(),
        1,
    ));
    rules.push(fetch::Rule::new(
        format!("https://example.org/?cm_fingerprint={nonce}"),
        "text/html; charset=utf-8",
        oop::DOCUMENT.to_vec(),
        1,
    ));
    if assets.transfer.is_some() {
        rules.extend(transfer::rules());
    }
    let mut interceptor = fetch::Interceptor { rules };
    let mut fetch_enabled = false;
    let mut granted = Vec::new();
    if assets.modes.fonts {
        granted.push("local-fonts");
    }
    if assets.modes.media {
        granted.extend(["camera", "microphone"]);
    }
    let budget = if assets.transfer.is_some() || assets.media.is_some() {
        600
    } else {
        210
    };
    let outcome: Result<()> = tokio::time::timeout(Duration::from_secs(budget), async {
        context(
            config,
            account,
            phase,
            "attestation",
            attest::native(cdp, config, account, &assets, policies).await?,
        )
        .await?;
        foreground::run(
            cdp,
            config,
            frame_proof::Parent {
                account,
                phase,
                session,
                target,
            },
            Duration::from_secs(if assets.media.is_some() { 300 } else { 30 }),
        )
        .await?;
        let (permission_proof, _) = permissions(cdp, session, assets.modes).await?;
        context(config, account, phase, "permissions", permission_proof).await?;
        interceptor.enable(cdp, session).await?;
        fetch_enabled = true;
        let expression = format!(
            "({})({})",
            assets.sample,
            serde_json::to_string(&active_options)?
        );
        fetch::begin(cdp, session, &expression).await?;
        let active = interceptor.poll(cdp, session).await?;
        context(config, account, phase, "document", active).await?;
        media::run_main(
            cdp,
            config,
            frame_proof::Parent {
                account,
                phase,
                session,
                target,
            },
            &assets,
        )
        .await?;
        transfer::run_main(
            cdp,
            config,
            frame_proof::Parent {
                account,
                phase,
                session,
                target,
            },
            &assets,
            &mut interceptor,
        )
        .await?;
        let (sample, proof) = service::run(
            cdp,
            session,
            &mut interceptor,
            &assets,
            &nonce,
            &service_body,
        )
        .await?;
        context(config, account, phase, "serviceWorkerProof", proof).await?;
        context(config, account, phase, "serviceWorker", sample).await?;
        let observed = oop::run(
            cdp,
            config,
            frame_proof::Parent {
                account,
                phase,
                session,
                target,
            },
            &mut interceptor,
            &assets,
            &nonce,
        )
        .await?;
        context(config, account, phase, "oopProof", observed.proof).await?;
        context(config, account, phase, "oopIframe", observed.sample).await?;
        if let Some(value) = observed.media {
            context(config, account, phase, "virtualMediaOop", value).await?;
        }
        if let Some(value) = observed.transfer {
            context(config, account, phase, "canvasTransferOop", value).await?;
        }
        if assets.modes.fonts
            && let Some(font) = &assets.font
        {
            context(
                config,
                account,
                phase,
                "fontProof",
                json!({"version":1,"nonce":nonce,"url":font_url,
                "fontSha256":assets::sha256(font),"fulfilledRequests":interceptor.count(&font_url),
                "cacheControlNoStore":true}),
            )
            .await?;
        }
        Ok(())
    })
    .await
    .unwrap_or_else(|error| Err(error.into()));
    let disabled = fetch::disable(cdp, session).await;
    let diagnosed = config.observe(account, phase, "network", &json!({
        "step":"fingerprint_exact_fetch","stage":"full_contexts","scopeCompleted":outcome.is_ok(),
        "browserAndMainEnableCompleted":fetch_enabled,"browserAndMainCleanupCompleted":disabled.is_ok(),
        "interception":interceptor.diagnostics()})).await;
    let state_cleaned = cdp
        .evaluate(session, "delete globalThis.__cmFingerprintNative")
        .await;
    let mut reset = Ok(());
    for name in granted {
        if let Err(error) = cdp
            .call(
                "Browser.setPermission",
                json!({"permission":{"name":name},
            "setting":"prompt","origin":"https://example.com","embeddedOrigin":"https://example.com"}),
                None,
            )
            .await
        {
            reset = Err(error);
        }
    }
    outcome?;
    disabled?;
    diagnosed?;
    state_cleaned?;
    reset?;
    input::run(cdp, config, account, phase, session, target).await?;
    Ok(())
}
