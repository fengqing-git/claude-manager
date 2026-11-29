use super::super::super::runtime_cdp::Cdp;
use super::super::Result;
use super::super::protocol::{Config, ensure};
use super::assets;
use cm_model::InstanceId;
use serde_json::{Value, json};
use std::time::Duration;

fn named_frame(tree: &Value, name: &str, depth: usize) -> Option<String> {
    if depth > 16 {
        return None;
    }
    if tree["frame"]["name"] == name {
        return tree["frame"]["id"].as_str().map(str::to_owned);
    }
    tree["childFrames"]
        .as_array()
        .filter(|rows| rows.len() <= 128)
        .and_then(|rows| {
            rows.iter()
                .find_map(|child| named_frame(child, name, depth + 1))
        })
}

async fn evaluate(cdp: &mut Cdp, session: &str, expression: &str) -> Result<Value> {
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
        "native acceptance probe raised a JavaScript exception",
    )?;
    Ok(value["result"]["value"].clone())
}

async fn activate_frame(cdp: &mut Cdp, session: &str) -> Result<()> {
    let name = format!(
        "cm-fingerprint-{}",
        InstanceId::generate().as_uuid().simple()
    );
    let create = r#"(()=>{const frame=document.createElement('iframe');
      frame.name=__NAME__;frame.title='Dedicated activated same-origin fingerprint fixture';
      frame.src='about:blank';globalThis.__cmFingerprintActivatedFrame=frame;
      document.body.append(frame);return true})()"#
        .replace("__NAME__", &serde_json::to_string(&name)?);
    ensure(
        evaluate(cdp, session, &create).await? == true,
        "same-origin diagnostic iframe was not created",
    )?;
    let frame = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let tree = cdp
                .call("Page.getFrameTree", json!({}), Some(session))
                .await?;
            if let Some(frame) = named_frame(&tree["frameTree"], &name, 0) {
                return Ok::<_, Box<dyn std::error::Error + Send + Sync>>(frame);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await??;
    let world = cdp
        .call(
            "Page.createIsolatedWorld",
            json!({"frameId":frame,
        "worldName":"cm-fingerprint-activation"}),
            Some(session),
        )
        .await?;
    let context = world["executionContextId"]
        .as_u64()
        .and_then(|value| u32::try_from(value).ok())
        .ok_or("same-origin diagnostic execution context missing")?;
    let activation = cdp
        .call(
            "Runtime.evaluate",
            json!({"contextId":context,"expression":"navigator.userActivation.hasBeenActive",
        "returnByValue":true,"userGesture":true}),
            Some(session),
        )
        .await?;
    ensure(
        activation["exceptionDetails"].is_null() && activation["result"]["value"] == true,
        "same-origin iframe did not receive actual test user activation",
    )
}

pub(super) async fn run(cdp: &mut Cdp, config: &Config, session: &str) -> Result<Value> {
    let output = config.output.clone();
    let assets = tokio::task::spawn_blocking(move || assets::load(&output)).await??;
    let activate = assets.as_ref().is_some_and(|assets| assets.modes.speech);
    let result: Result<Value> = async {
        if activate {
            activate_frame(cdp, session).await?;
        }
        evaluate(cdp, session, &config.probe_expression).await
    }
    .await;
    if activate {
        let cleaned = cdp.evaluate(session,
            "(()=>{globalThis.__cmFingerprintActivatedFrame?.remove();delete globalThis.__cmFingerprintActivatedFrame;return true})()"
        ).await;
        if result.is_ok() {
            ensure(
                cleaned? == true,
                "activated diagnostic iframe cleanup failed",
            )?;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activation_only_selects_the_exact_owned_frame_and_bounds_recursion() {
        let tree = json!({"frame":{"id":"main"},"childFrames":[{"frame":{"id":"owned","name":"private-name"}}]});
        assert_eq!(
            named_frame(&tree, "private-name", 0).as_deref(),
            Some("owned")
        );
        assert!(named_frame(&tree, "other", 0).is_none());
        assert!(named_frame(&tree, "private-name", 17).is_none());
    }
}
