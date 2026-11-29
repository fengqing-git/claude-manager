use super::super::super::runtime_cdp::Cdp;
use super::super::Result;
use super::super::protocol::{Config, ensure};
use super::assets::Assets;
use super::attest;
use super::fetch::{Interceptor, begin};
use super::frame_proof::{self, Parent};
use super::{media, media_frame, transfer};
use serde_json::{Value, json};
use std::time::Duration;

pub(super) const DOCUMENT: &[u8] = b"<!doctype html><meta charset=utf-8><title>Dedicated OOP fingerprint fixture</title><body><p>Owned cross-site diagnostic frame.</p>";

pub(super) struct Samples {
    pub(super) sample: Value,
    pub(super) proof: Value,
    pub(super) media: Option<Value>,
    pub(super) transfer: Option<Value>,
}

async fn target(cdp: &mut Cdp, url: &str, interceptor: &mut Interceptor) -> Result<String> {
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            interceptor.drain(cdp).await?;
            let value = cdp.call("Target.getTargets", json!({}), None).await?;
            if let Some(row) = value["targetInfos"]
                .as_array()
                .filter(|rows| rows.len() <= 128)
                .and_then(|rows| {
                    rows.iter()
                        .find(|row| row["type"] == "iframe" && row["url"] == url)
                })
            {
                return Ok(row["targetId"]
                    .as_str()
                    .filter(|value| !value.is_empty() && value.len() <= 128)
                    .ok_or("missing native OOP target ID")?
                    .to_owned());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await?
}

pub(super) async fn run(
    cdp: &mut Cdp,
    config: &Config,
    parent: Parent<'_>,
    interceptor: &mut Interceptor,
    assets: &Assets,
    nonce: &str,
) -> Result<Samples> {
    let main_session = parent.session;
    let main_target = parent.target;
    let url = format!("https://example.org/?cm_fingerprint={nonce}");
    let create = r#"new Promise((resolve,reject)=>{
      const frame=document.createElement('iframe');frame.title='Dedicated out-of-process fingerprint fixture';
      frame.allow=__ALLOW__;
      globalThis.__cmFingerprintOopFrame=frame;
      const timer=setTimeout(()=>reject(Error('OOP load timeout')),15000);
      frame.onload=()=>{clearTimeout(timer);resolve({loaded:true})};
      frame.onerror=()=>{clearTimeout(timer);reject(Error('OOP load failed'))};
      frame.src=__URL__;document.body.append(frame);
    })"#.replace("__URL__", &serde_json::to_string(&url)?)
        .replace("__ALLOW__", &serde_json::to_string(if assets.media.is_some() { media_frame::OOP_ALLOW }
            else { "camera 'none'; microphone 'none'; geolocation 'none'" })?);
    let mut child_session = None;
    let mut reset_media_permissions = false;
    let outcome: Result<Samples> = async {
        begin(cdp, main_session, &create).await?;
        ensure(interceptor.poll(cdp, main_session).await?["loaded"] == true && interceptor.count(&url) == 1,
               "owned cross-site OOP document did not actually load")?;
        let child_target = target(cdp, &url, interceptor).await?;
        ensure(child_target != main_target, "OOP and main targets must be distinct")?;
        let attached = cdp.call("Target.attachToTarget", json!({"targetId":child_target,"flatten":true}), None).await?;
        let session = attached["sessionId"].as_str().ok_or("missing OOP CDP session")?.to_owned();
        child_session = Some(session.clone());
        let link = frame_proof::verify(cdp, config, parent, &session, &child_target, &url, "full_contexts").await?;
        let renderers = attest::renderers(cdp, config, parent.account, parent.phase).await?;
        if assets.media.is_some() {
            ensure(link.allow == media_frame::OOP_ALLOW, "native OOP parent media delegation differs")?;
            reset_media_permissions = true;
            media::oop_permissions(cdp, "granted").await?;
        }
        let expression = format!("({})({})", assets.sample, serde_json::to_string(&json!({"context":"oopIframe","speak":assets.modes.speech}))?);
        begin(cdp, &session, &expression).await?;
        let sample = interceptor.poll(cdp, &session).await?;
        let virtual_media = if assets.media.is_some() {
            let world = media_frame::world(cdp, &session, &link.child_frame).await?;
            Some(media::sample(cdp, &session, assets, media::proof(assets, media::ObservationFrame {
                role:"oopif",main_target,target:&child_target,main_frame:&link.main_frame,
                frame:&link.child_frame,world,allow:&link.allow})?, world).await?)
        } else { None };
        let canvas_transfer = if assets.transfer.is_some() {
            let world = media_frame::world(cdp, &session, &link.child_frame).await?;
            Some(transfer::sample(cdp, &session, assets, transfer::Frame {role:"oopif",
                main_target,target:&child_target,main_frame:&link.main_frame,frame:&link.child_frame,
                allow:&link.allow}, world, interceptor).await?)
        } else { None };
        let proof = json!({"version":1,"nonce":nonce,"origin":"https://example.org","url":url,
            "mainTargetId":main_target,"iframeTargetId":child_target,"mainFrameId":link.main_frame,"frameId":link.child_frame,
            "mainOrigin":"https://example.com","frameTreeLinked":true,"targetType":"iframe",
            "attached":true,"documentFulfilled":true,"rendererIdentities":renderers,"targetPidAttributed":false});
        Ok(Samples { sample, proof, media: virtual_media, transfer: canvas_transfer })
    }.await;
    let permissions_reset = if reset_media_permissions {
        media::oop_permissions(cdp, "prompt").await
    } else {
        Ok(())
    };
    let detached = if let Some(session) = child_session {
        cdp.call(
            "Target.detachFromTarget",
            json!({"sessionId":session}),
            None,
        )
        .await
        .map(|_| ())
    } else {
        Ok(())
    };
    let removed = cdp.evaluate(main_session,
        "(()=>{globalThis.__cmFingerprintOopFrame?.remove();delete globalThis.__cmFingerprintOopFrame;return true})()"
    ).await;
    if outcome.is_ok() {
        permissions_reset?;
        detached?;
        ensure(removed? == true, "dedicated OOP frame cleanup failed")?;
    }
    outcome
}
