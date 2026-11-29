use super::super::super::runtime_cdp::Cdp;
use super::super::Result;
use super::super::protocol::Config;
use super::{assets, attest, context, fetch, foreground, frame_proof, permissions};
use cm_model::InstanceId;
use serde_json::{Value, json};
use std::time::Duration;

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
    let font_url = format!("https://example.com/__cm_fingerprint/{nonce}/font.woff");
    let mut options = json!({"context":"capturedDocument","localFonts":assets.modes.fonts,
        "localFontBlob":assets.modes.fonts,"speak":assets.modes.speech,"fakeMediaAttested":assets.modes.media});
    let mut rules = Vec::new();
    if assets.modes.fonts
        && let Some(font) = &assets.font
    {
        options["fontUrl"] = json!(font_url);
        rules.push(fetch::Rule::new(
            font_url.clone(),
            "font/woff",
            font.clone(),
            1,
        ));
    }
    let enabled = !rules.is_empty();
    let mut interceptor = fetch::Interceptor { rules };
    let mut fetch_enabled = false;
    let mut granted = Vec::new();
    if assets.modes.fonts {
        granted.push("local-fonts");
    }
    if assets.modes.media {
        granted.extend(["camera", "microphone"]);
    }
    let outcome: Result<()> = tokio::time::timeout(Duration::from_secs(120), async {
        let attestation = attest::native(cdp, config, account, &assets, policies).await?;
        foreground::run(
            cdp,
            config,
            frame_proof::Parent {
                account,
                phase,
                session,
                target,
            },
            Duration::from_secs(30),
        )
        .await?;
        let (permission_proof, _) = permissions(cdp, session, assets.modes).await?;
        if enabled {
            interceptor.enable(cdp, session).await?;
            fetch_enabled = true;
        }
        let expression = format!("({})({})", assets.sample, serde_json::to_string(&options)?);
        fetch::begin(cdp, session, &expression).await?;
        let sample = interceptor.poll(cdp, session).await?;
        let font_proof = if assets.modes.fonts {
            assets.font.as_ref().map(|font| {
                json!({"version":1,"nonce":nonce,"url":font_url,
                "fontSha256":assets::sha256(font),"fulfilledRequests":interceptor.count(&font_url),
                "cacheControlNoStore":true})
            })
        } else {
            None
        };
        context(
            config,
            account,
            phase,
            "capturedProof",
            json!({"version":1,"captureGateActive":true,
            "scope":"repeat_same_origin_main_only","newWorkerOrIframeCreated":false,
            "attestation":attestation,"permissions":permission_proof,"fontProof":font_proof}),
        )
        .await?;
        context(config, account, phase, "capturedDocument", sample).await?;
        Ok(())
    })
    .await
    .unwrap_or_else(|error| Err(error.into()));
    let disabled = if enabled {
        fetch::disable(cdp, session).await
    } else {
        Ok(())
    };
    let diagnosed = config.observe(account, phase, "network", &json!({
        "step":"fingerprint_exact_fetch","stage":"captured_main","scopeCompleted":outcome.is_ok(),
        "browserAndMainEnableCompleted":fetch_enabled,"browserAndMainCleanupCompleted":disabled.is_ok(),
        "interception":interceptor.diagnostics()})).await;
    let cleaned = cdp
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
    cleaned?;
    reset?;
    Ok(())
}
