//! Claude Code launch options as a setting, against an in-process daemon with the simulated
//! runtime: the catalog, the patch rules, keeping them across restarts and backups, and
//! reading whether the Claude extension is in an account's browser. The CLI's tests follow
//! the options into the arguments of a session.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_client::Client;
use cm_model::InstanceId;
use cm_proto::method;
use cm_proto::{ErrorCode, InstancePatch, InstanceTarget, UpdateInstance};
use common::{TestDaemon, backup, fast_timing, ready_instance};

async fn set(
    client: &Client,
    id: InstanceId,
    options: &[&str],
) -> Result<Vec<String>, cm_proto::ApiError> {
    let view = client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id,
            patch: InstancePatch {
                claude_options: Some(options.iter().map(|id| (*id).to_owned()).collect()),
                ..InstancePatch::default()
            },
        })
        .await?;
    Ok(view.instance.claude_options)
}

async fn stored(client: &Client, id: InstanceId) -> Vec<String> {
    client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: id.to_string(),
        })
        .await
        .unwrap()
        .instance
        .claude_options
}

#[tokio::test]
async fn the_catalog_is_offered_and_new_accounts_start_fullscreen() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let catalog = client
        .call::<method::ClaudeLaunchOptions>(())
        .await
        .unwrap();
    let ids: Vec<&str> = catalog.iter().map(|option| option.id.as_str()).collect();
    assert_eq!(
        ids,
        ["chrome", "skip-permissions", "code-mode", "fullscreen"]
    );
    assert_eq!(catalog[0].flags, ["--chrome"]);
    assert!(catalog[1].is_risky);
    let code_mode = &catalog[2];
    assert!(code_mode.flags.is_empty());
    assert_eq!(code_mode.env.len(), 1);
    assert_eq!(code_mode.env[0].name, "CLAUDE_CODE_EXPERIMENTAL_CODE_MODE");
    assert_eq!(code_mode.env[0].value, "1");
    assert!(code_mode.is_experimental && !code_mode.is_for_print_mode && !code_mode.is_risky);
    let fullscreen = &catalog[3];
    assert_eq!(fullscreen.env[0].name, "CLAUDE_CODE_NO_FLICKER");
    assert!(!fullscreen.is_for_app && !fullscreen.is_for_print_mode);
    let view = ready_instance(&client, "Work").await;
    assert_eq!(view.instance.claude_options, ["fullscreen"]);
    daemon.stop().await;
}

#[tokio::test]
async fn a_patch_is_checked_tidied_and_kept_across_restarts() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = ready_instance(&client, "Work").await.instance.id;

    let options = set(&client, id, &["skip-permissions", "chrome", "chrome"])
        .await
        .unwrap();
    assert_eq!(options, ["chrome", "skip-permissions"]);
    let refused = set(&client, id, &["chrome", "turbo"]).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidRequest);
    assert_eq!(refused.param("option"), Some("turbo"));
    let malformed = set(&client, id, &["--chrome"]).await.unwrap_err();
    assert_eq!(malformed.code, ErrorCode::InvalidRequest);
    assert_eq!(
        stored(&client, id).await,
        ["chrome", "skip-permissions"],
        "a refused patch changes nothing"
    );
    let untouched = client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id,
            patch: InstancePatch {
                lan_access: Some(true),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();
    assert_eq!(
        untouched.instance.claude_options,
        ["chrome", "skip-permissions"]
    );
    assert!(!untouched.status.pending_restart);

    assert_eq!(
        set(&client, id, &["code-mode", "skip-permissions", "chrome"])
            .await
            .unwrap(),
        ["chrome", "code-mode", "skip-permissions"]
    );

    drop(client);
    let dir = daemon.stop().await;
    let daemon = TestDaemon::start_in(dir, fast_timing()).await;
    let client = daemon.client().await;
    assert_eq!(
        stored(&client, id).await,
        ["chrome", "code-mode", "skip-permissions"]
    );
    assert!(set(&client, id, &[]).await.unwrap().is_empty());
    daemon.stop().await;
}

#[tokio::test]
async fn backups_carry_them_and_leave_the_key_out_when_there_are_none() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = ready_instance(&client, "Work").await.instance.id;
    let files = tempfile::tempdir().unwrap();

    let fresh = files.path().join("fresh.cmbackup");
    backup::create(&client, &fresh).await.unwrap();
    let contents = backup::decrypt(&fresh, backup::PASSWORD);
    assert_eq!(
        contents["instances"][0]["claudeOptions"],
        serde_json::json!(["fullscreen"]),
        "a new account's fullscreen interface"
    );

    set(&client, id, &[]).await.unwrap();
    let empty = files.path().join("empty.cmbackup");
    backup::create(&client, &empty).await.unwrap();
    let contents = backup::decrypt(&empty, backup::PASSWORD);
    let account = contents["instances"][0].as_object().unwrap();
    assert!(!account.contains_key("claudeOptions"), "{account:?}");

    set(&client, id, &["chrome"]).await.unwrap();
    let path = files.path().join("settings.cmbackup");
    backup::create(&client, &path).await.unwrap();
    let contents = backup::decrypt(&path, backup::PASSWORD);
    assert_eq!(
        contents["instances"][0]["claudeOptions"],
        serde_json::json!(["chrome"])
    );

    set(&client, id, &[]).await.unwrap();
    backup::restore(&client, &path).await.unwrap();
    assert_eq!(stored(&client, id).await, ["chrome"]);
    backup::restore(&client, &empty).await.unwrap();
    assert!(
        stored(&client, id).await.is_empty(),
        "turned off, or from before there were any"
    );
    backup::restore(&client, &fresh).await.unwrap();
    assert_eq!(stored(&client, id).await, ["fullscreen"]);
    daemon.stop().await;
}

#[tokio::test]
async fn the_claude_extension_is_read_from_the_account_browser_profile() {
    let daemon = TestDaemon::start_with_host_browser().await;
    let client = daemon.client().await;
    let id = ready_instance(&client, "Work").await.instance.id;
    let ask = |instance: String| {
        let client = &client;
        async move {
            client
                .call::<method::BrowserClaudeExtension>(InstanceTarget { instance })
                .await
        }
    };
    let status = ask("Work".into()).await.unwrap();
    assert_eq!(status.instance, id);
    assert!(!status.is_installed);

    let version = daemon
        .paths
        .instance_dir(id)
        .join("browser/Default/Extensions/fcoeoabgfenejglbffodgkkbkcdhcgfn/1.0.66_0");
    std::fs::create_dir_all(&version).unwrap();
    std::fs::write(version.join("manifest.json"), b"{}").unwrap();
    assert!(ask(id.to_string()).await.unwrap().is_installed);
    std::fs::remove_dir_all(version.parent().unwrap()).unwrap();
    assert!(
        !ask("claude1".into()).await.unwrap().is_installed,
        "uninstalled"
    );

    let missing = ask("Nobody".into()).await.unwrap_err();
    assert_eq!(missing.code, ErrorCode::NotFound);
    daemon.stop().await;
}
