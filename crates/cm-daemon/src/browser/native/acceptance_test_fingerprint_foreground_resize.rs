use super::super::super::runtime_cdp::Cdp;
use super::super::Result;
use super::super::protocol::{Config, ensure};
use super::frame_proof::Parent;
use serde_json::{Value, json};
use std::time::Duration;

pub(super) fn selected() -> bool {
    cm_platform::env_override(cm_platform::EnvOverride::NativeFirstFrameDiagnostic).as_deref()
        == Some(std::ffi::OsStr::new("resize"))
}

pub(super) async fn run(cdp: &mut Cdp, config: &Config, parent: Parent<'_>) -> Result<()> {
    let before = cdp
        .call(
            "Browser.getWindowForTarget",
            json!({"targetId":parent.target}),
            None,
        )
        .await?;
    let window = before["windowId"]
        .as_i64()
        .ok_or("native diagnostic window ID is missing")?;
    let width = before["bounds"]["width"]
        .as_i64()
        .filter(|value| (400..=8191).contains(value))
        .ok_or("native diagnostic window width is invalid")?;
    ensure(
        before["bounds"]["windowState"] == "normal",
        "native diagnostic needs its normal test window",
    )?;
    cdp.call(
        "Browser.setWindowBounds",
        json!({"windowId":window,"bounds":{"width":width+1}}),
        None,
    )
    .await?;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let changed = cdp
        .call(
            "Browser.getWindowForTarget",
            json!({"targetId":parent.target}),
            None,
        )
        .await;
    let restored = cdp
        .call(
            "Browser.setWindowBounds",
            json!({"windowId":window,"bounds":{"width":width}}),
            None,
        )
        .await;
    restored?;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let after = cdp
        .call(
            "Browser.getWindowForTarget",
            json!({"targetId":parent.target}),
            None,
        )
        .await?;
    let document: Value = cdp.evaluate(parent.session,
        "({visible:document.visibilityState,focus:document.hasFocus(),inner:[innerWidth,innerHeight],outer:[outerWidth,outerHeight],screen:[screen.width,screen.height,devicePixelRatio]})").await?;
    config.observe(parent.account, parent.phase, "network", &json!({"nativeFirstFrameResizeDiagnostic":{
        "before":before,"changed":changed.unwrap_or_else(|_| json!({"inspectionFailed":true})),"after":after,
        "document":document,"normalInitialShowVerified":false,"screenOrDPREmulationUsed":false,
        "windowWidthRestored":after["bounds"]["width"] == width}})).await?;
    ensure(
        after["bounds"]["width"] == width,
        "native diagnostic window width was not restored",
    )
}
