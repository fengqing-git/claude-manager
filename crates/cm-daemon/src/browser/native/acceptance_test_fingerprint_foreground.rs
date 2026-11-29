use super::super::super::runtime_cdp::Cdp;
use super::super::Result;
use super::super::protocol::Config;
use super::foreground_resize;
use super::frame_proof::Parent;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

#[derive(Debug, thiserror::Error)]
#[error("native fingerprint foreground visibility timeout: {0}")]
struct ForegroundTimeout(#[source] tokio::time::error::Elapsed);

async fn document(cdp: &mut Cdp, session: &str) -> Value {
    cdp.evaluate(session, r#"({ready:document.readyState,visibility:document.visibilityState,
        focus:document.hasFocus(),inner:[innerWidth,innerHeight],outer:[outerWidth,outerHeight],
        screen:[screen.width,screen.height,screen.availWidth,screen.availHeight],embedded:window!==top})"#)
        .await.unwrap_or_else(|_| json!({"inspectionFailed":true}))
}

pub(super) async fn run(
    cdp: &mut Cdp,
    config: &Config,
    parent: Parent<'_>,
    wait: Duration,
) -> Result<()> {
    config.observe(parent.account, parent.phase, "network", &json!({"fingerprintForegroundWaiting":{
        "mainTargetId":parent.target,"timeoutSeconds":wait.as_secs(),"document":document(cdp,parent.session).await}})).await?;
    cdp.call(
        "Target.activateTarget",
        json!({"targetId":parent.target}),
        None,
    )
    .await?;
    cdp.call("Page.bringToFront", json!({}), Some(parent.session))
        .await?;
    let outcome = tokio::time::timeout(wait, async {
        let started = Instant::now();
        let mut last_activation = Instant::now();
        let mut diagnosed = false;
        loop {
            if cdp
                .evaluate(parent.session, "document.visibilityState==='visible'")
                .await?
                == true
            {
                return Ok::<_, Box<dyn std::error::Error + Send + Sync>>(());
            }
            if last_activation.elapsed() >= Duration::from_secs(2) {
                cdp.call(
                    "Target.activateTarget",
                    json!({"targetId":parent.target}),
                    None,
                )
                .await?;
                cdp.call("Page.bringToFront", json!({}), Some(parent.session))
                    .await?;
                last_activation = Instant::now();
            }
            if !diagnosed
                && foreground_resize::selected()
                && started.elapsed() >= Duration::from_secs(5)
            {
                diagnosed = true;
                foreground_resize::run(cdp, config, parent).await?;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    match outcome {
        Ok(value) => value,
        Err(elapsed) => {
            let window = cdp
                .call(
                    "Browser.getWindowForTarget",
                    json!({"targetId":parent.target}),
                    None,
                )
                .await
                .unwrap_or_else(|_| json!({"inspectionFailed":true}));
            let value = json!({"fingerprintForegroundTimeout":{"document":document(cdp,parent.session).await,
                "window":window,"mainTargetId":parent.target,"timeoutSeconds":wait.as_secs()}});
            config
                .observe(parent.account, parent.phase, "network", &value)
                .await?;
            Err(ForegroundTimeout(elapsed).into())
        }
    }
}
