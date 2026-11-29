use super::super::super::runtime_cdp::Cdp;
use super::super::Result;
use super::super::protocol::{Config, ensure};
use super::assets::Assets;
use super::frame_proof::Parent;
use super::{context, media_frame};
use serde_json::{Value, json};

#[path = "acceptance_test_fingerprint_media_lifecycle.rs"]
mod lifecycle;

const MAX_MEDIA_RESULT: usize = 4 * 1024 * 1024;

pub(super) struct ObservationFrame<'a> {
    pub(super) role: &'a str,
    pub(super) main_target: &'a str,
    pub(super) target: &'a str,
    pub(super) main_frame: &'a str,
    pub(super) frame: &'a str,
    pub(super) world: u32,
    pub(super) allow: &'a str,
}

pub(super) async fn sample(
    cdp: &mut Cdp,
    session: &str,
    assets: &Assets,
    native: Value,
    world: u32,
) -> Result<Value> {
    let media = assets
        .media
        .as_ref()
        .ok_or("virtual media source was not selected")?;
    let (value, permission_lifecycle) =
        lifecycle::run(cdp, session, world, &media.sample, &native).await?;
    let observation = json!({"version":1,"native":native,"sample":value,
        "permissionLifecycle":permission_lifecycle});
    ensure(
        serde_json::to_vec(&observation)?.len() <= MAX_MEDIA_RESULT,
        "actual virtual media result exceeded its dedicated bound",
    )?;
    Ok(observation)
}

pub(super) fn proof(assets: &Assets, observation: ObservationFrame<'_>) -> Result<Value> {
    let ObservationFrame {
        role,
        main_target,
        target,
        main_frame,
        frame,
        world,
        allow,
    } = observation;
    ensure(
        matches!(role, "main" | "iframe" | "oopif"),
        "unknown virtual media document role",
    )?;
    let origin = if role == "oopif" {
        "https://example.org"
    } else {
        "https://example.com"
    };
    Ok(
        json!({"context":role,"privateMediaSampleSha256":assets.media.as_ref().ok_or("media source missing")?.sha256,
        "origin":origin,"mainTargetId":main_target,"targetId":target,"mainFrameId":main_frame,"frameId":frame,
        "parentFrameId":if role == "main" {None} else {Some(main_frame)},"executionContextId":world,
        "targetType":if role == "oopif" {"iframe"} else {"page"},"parentPolicy":allow,
        "permissionOrigin":origin,"permissionSettings":{"camera":"granted","microphone":"granted"},
        "permissionParameters":{"origin":"https://example.com","embeddedOrigin":origin}}),
    )
}

pub(super) async fn run_main(
    cdp: &mut Cdp,
    config: &Config,
    parent: Parent<'_>,
    assets: &Assets,
) -> Result<()> {
    if assets.media.is_none() {
        return Ok(());
    }
    let tree = cdp
        .call("Page.getFrameTree", json!({}), Some(parent.session))
        .await?;
    let frame = &tree["frameTree"]["frame"];
    ensure(
        frame["securityOrigin"] == "https://example.com" && frame["id"] == parent.target,
        "native media main target does not match the active owned page",
    )?;
    let main_frame = frame["id"]
        .as_str()
        .ok_or("native main media frame missing")?;
    let world = media_frame::world(cdp, parent.session, main_frame).await?;
    let main = sample(
        cdp,
        parent.session,
        assets,
        proof(
            assets,
            ObservationFrame {
                role: "main",
                main_target: parent.target,
                target: parent.target,
                main_frame,
                frame: main_frame,
                world,
                allow: "",
            },
        )?,
        world,
    )
    .await?;
    context(
        config,
        parent.account,
        parent.phase,
        "virtualMediaMain",
        main,
    )
    .await?;
    let name = format!(
        "cm-virtual-media-{}",
        cm_model::InstanceId::generate().as_uuid().simple()
    );
    let outcome: Result<()> = async {
        let (frame, world, allow) =
            media_frame::create(cdp, config, parent, &name, main_frame).await?;
        let iframe = sample(
            cdp,
            parent.session,
            assets,
            proof(
                assets,
                ObservationFrame {
                    role: "iframe",
                    main_target: parent.target,
                    target: parent.target,
                    main_frame,
                    frame: &frame,
                    world,
                    allow: &allow,
                },
            )?,
            world,
        )
        .await?;
        context(
            config,
            parent.account,
            parent.phase,
            "virtualMediaIframe",
            iframe,
        )
        .await
    }
    .await;
    let removed = media_frame::remove(cdp, parent.session).await;
    outcome?;
    removed
}

pub(super) async fn oop_permissions(cdp: &mut Cdp, setting: &str) -> Result<()> {
    ensure(
        matches!(setting, "granted" | "prompt"),
        "bounded media permission setting required",
    )?;
    let mut outcome = Ok(());
    for name in ["camera", "microphone"] {
        if let Err(error) = cdp
            .call(
                "Browser.setPermission",
                json!({"permission":{"name":name},
            "setting":setting,"origin":"https://example.com","embeddedOrigin":"https://example.org"}),
                None,
            )
            .await
        {
            outcome = Err(error);
        }
    }
    outcome.map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn media_observation_has_a_separate_bounded_payload() {
        assert_eq!(MAX_MEDIA_RESULT, 4 * 1024 * 1024);
        assert_eq!(super::super::media_assets::MAX_MEDIA_SOURCE, 32768);
        assert_eq!(super::super::assets::MAX_SOURCE, 65536);
    }
}
