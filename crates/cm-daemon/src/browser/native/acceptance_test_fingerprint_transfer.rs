use super::super::super::runtime_cdp::Cdp;
use super::super::Result;
use super::super::protocol::{Config, ensure};
use super::assets::Assets;
use super::fetch::{Interceptor, Rule};
use super::frame_proof::Parent;
use super::{context, media_frame};
use serde_json::{Value, json};
use std::time::Duration;

const STATE: &str = "globalThis.__cmCanvasTransferNative";
const MAX_RESULT: usize = 2 * 1024 * 1024;
const IMAGE_PATH: &str = "/cm-canvas-transfer-taint.png";
const IMAGE: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0,
    0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 8, 215, 99, 248, 207, 192, 240, 31, 0, 5,
    0, 1, 255, 114, 156, 82, 103, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

pub(super) struct Frame<'a> {
    pub(super) role: &'a str,
    pub(super) main_target: &'a str,
    pub(super) target: &'a str,
    pub(super) main_frame: &'a str,
    pub(super) frame: &'a str,
    pub(super) allow: &'a str,
}

pub(super) fn rules() -> Vec<Rule> {
    ["https://example.com", "https://example.org"]
        .into_iter()
        .map(|origin| {
            Rule::new(
                format!("{origin}{IMAGE_PATH}"),
                "image/png",
                IMAGE.to_vec(),
                if origin.ends_with(".org") { 2 } else { 1 },
            )
        })
        .collect()
}

pub(super) async fn sample(
    cdp: &mut Cdp,
    session: &str,
    assets: &Assets,
    frame: Frame<'_>,
    world: u32,
    interceptor: &mut Interceptor,
) -> Result<Value> {
    let source = assets
        .transfer
        .as_ref()
        .ok_or("Canvas transfer source was not selected")?;
    ensure(
        matches!(frame.role, "main" | "iframe" | "oopif"),
        "unknown Canvas transfer realm",
    )?;
    let origin = if frame.role == "oopif" {
        "https://example.org"
    } else {
        "https://example.com"
    };
    let taint_origin = if frame.role == "oopif" {
        "https://example.com"
    } else {
        "https://example.org"
    };
    let native = json!({"context":frame.role,"privateTransferSampleSha256":source.sha256,
        "origin":origin,"mainTargetId":frame.main_target,"targetId":frame.target,
        "mainFrameId":frame.main_frame,"frameId":frame.frame,"executionContextId":world,
        "parentFrameId":if frame.role == "main" {None} else {Some(frame.main_frame)},
        "targetType":if frame.role == "oopif" {"iframe"} else {"page"},"parentPolicy":frame.allow});
    let invocation = format!(
        "({})({})",
        source.sample,
        json!({"taintUrl":format!("{taint_origin}{IMAGE_PATH}")})
    );
    let expression = format!(
        r#"(()=>{{{STATE}={{state:'pending'}};
        Promise.resolve().then(()=>({invocation})).then(value=>{{{STATE}={{state:'done',value}}}},
          error=>{{{STATE}={{state:'failed',error:String(error?.name||'Error').slice(0,80)}}}});return true;}})()"#
    );
    let started = cdp
        .call(
            "Runtime.evaluate",
            json!({"contextId":world,"expression":expression,
        "awaitPromise":false,"returnByValue":true,"userGesture":true}),
            Some(session),
        )
        .await?;
    ensure(
        started["exceptionDetails"].is_null() && started["result"]["value"] == true,
        "actual Canvas transfer probe did not start",
    )?;
    let result: Value = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            interceptor.drain(cdp).await?;
            let row = cdp
                .call(
                    "Runtime.evaluate",
                    json!({"contextId":world,"expression":STATE,
                "returnByValue":true}),
                    Some(session),
                )
                .await?;
            ensure(
                row["exceptionDetails"].is_null(),
                "Canvas transfer world disappeared",
            )?;
            let state = &row["result"]["value"];
            match state["state"].as_str() {
                Some("done") => {
                    return Ok::<_, Box<dyn std::error::Error + Send + Sync>>(
                        state["value"].clone(),
                    );
                }
                Some("pending") => tokio::time::sleep(Duration::from_millis(50)).await,
                _ => return Err("actual Canvas transfer probe failed".into()),
            }
        }
    })
    .await??;
    let observation = json!({"version":1,"native":native,"sample":result});
    ensure(
        serde_json::to_vec(&observation)?.len() <= MAX_RESULT,
        "actual Canvas transfer evidence exceeded its dedicated bound",
    )?;
    Ok(observation)
}

pub(super) async fn run_main(
    cdp: &mut Cdp,
    config: &Config,
    parent: Parent<'_>,
    assets: &Assets,
    interceptor: &mut Interceptor,
) -> Result<()> {
    if assets.transfer.is_none() {
        return Ok(());
    }
    let tree = cdp
        .call("Page.getFrameTree", json!({}), Some(parent.session))
        .await?;
    let frame = &tree["frameTree"]["frame"];
    ensure(
        frame["securityOrigin"] == "https://example.com" && frame["id"] == parent.target,
        "native Canvas transfer main target differs from the owned active page",
    )?;
    let main_frame = frame["id"]
        .as_str()
        .ok_or("Canvas transfer main frame is missing")?;
    let world = media_frame::world(cdp, parent.session, main_frame).await?;
    let main = sample(
        cdp,
        parent.session,
        assets,
        Frame {
            role: "main",
            main_target: parent.target,
            target: parent.target,
            main_frame,
            frame: main_frame,
            allow: "",
        },
        world,
        interceptor,
    )
    .await?;
    context(
        config,
        parent.account,
        parent.phase,
        "canvasTransferMain",
        main,
    )
    .await?;
    let name = format!(
        "cm-canvas-transfer-{}",
        cm_model::InstanceId::generate().as_uuid().simple()
    );
    let outcome: Result<()> = async {
        let (frame, world, allow) =
            media_frame::create(cdp, config, parent, &name, main_frame).await?;
        let iframe = sample(
            cdp,
            parent.session,
            assets,
            Frame {
                role: "iframe",
                main_target: parent.target,
                target: parent.target,
                main_frame,
                frame: &frame,
                allow: &allow,
            },
            world,
            interceptor,
        )
        .await?;
        context(
            config,
            parent.account,
            parent.phase,
            "canvasTransferIframe",
            iframe,
        )
        .await
    }
    .await;
    let removed = media_frame::remove(cdp, parent.session).await;
    outcome?;
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taint_images_are_two_exact_cross_origin_get_fixtures() {
        let values = rules();
        assert_eq!(values.len(), 2);
        assert_eq!(
            values[0].url,
            "https://example.com/cm-canvas-transfer-taint.png"
        );
        assert_eq!(values[0].limit, 1);
        assert_eq!(
            values[1].url,
            "https://example.org/cm-canvas-transfer-taint.png"
        );
        assert_eq!(values[1].limit, 2);
        assert!(
            values
                .iter()
                .all(|rule| rule.mime == "image/png" && rule.body == IMAGE)
        );
        assert_eq!(MAX_RESULT, 2 * 1024 * 1024);
    }
}
