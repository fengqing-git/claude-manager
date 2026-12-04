//! Updates of the app through the daemon's protocol, against in-process stand-ins for GitHub
//! Releases and the account server: checking the signed pointer, downloading with resume
//! through a fresh address each time, refusing what doesn't match the signed release, keeping
//! one download, failing quietly when the release site can't say, and the account server's
//! required state.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use cm_client::Client;
use cm_daemon::auth::fake::{
    FakeAccountServer, FakeGitHub, FakeGitHubFailure, FakeHost, FakeSigner,
};
use cm_daemon::{Endpoints, Membership, Options, ReleaseConfig, RuntimeChoice};
use cm_model::LanguagePreference;
use cm_proto::method;
use cm_proto::{ErrorCode, Event, PreferencesPatch, StartInstance, UpdateState, UpdateStatus};
use common::membership::{self, EMAIL};
use common::{TestDaemon, fast_timing, next_event, test_shortcuts};
use tempfile::TempDir;

const PLATFORM: &str = "macos-arm64";

fn release_bytes(seed: u8) -> Vec<u8> {
    (0..200_000_u32).map(|index| (index as u8) ^ seed).collect()
}

struct Setup {
    github: FakeGitHub,
    server: FakeAccountServer,
    daemon: TestDaemon,
    client: Client,
}

async fn setup() -> Setup {
    let github = FakeGitHub::start().await;
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    let daemon = launch(github.config(), &server).await;
    let client = daemon.client().await;
    // The check every daemon makes as it starts must not land in the middle of a test.
    let deadline = tokio::time::Instant::now() + common::WAIT;
    while !github
        .requests()
        .iter()
        .any(|request| request.host == FakeHost::Site)
    {
        assert!(tokio::time::Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    while status(&client).await.state == UpdateState::Checking {
        assert!(tokio::time::Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    Setup {
        github,
        server,
        daemon,
        client,
    }
}

async fn launch(releases: ReleaseConfig, server: &FakeAccountServer) -> TestDaemon {
    let dir = TempDir::new().unwrap();
    let shortcuts = test_shortcuts(dir.path(), "/bin/zsh");
    let home = shortcuts.home.clone();
    let config = server.config().with_intervals(membership::quick());
    TestDaemon::launch_with(dir, |paths, secrets, open_app| Options {
        paths: paths.clone(),
        runtime: RuntimeChoice::Fake,
        secrets,
        home,
        timing: fast_timing(),
        shortcuts,
        endpoints: Endpoints {
            membership: Membership::Server(config),
            releases,
            ..Endpoints::unchecked()
        },
        open_app,
        guest_browser: cm_daemon::GuestBrowserChoice::Always,
    })
    .await
}

async fn check(client: &Client) -> UpdateStatus {
    client.call::<method::UpdateCheck>(()).await.unwrap()
}

async fn status(client: &Client) -> UpdateStatus {
    client.call::<method::UpdateStatusGet>(()).await.unwrap()
}

/// Waits for the download to end, ready or failed.
async fn downloaded(client: &Client) -> UpdateStatus {
    let deadline = tokio::time::Instant::now() + common::WAIT;
    loop {
        let status = status(client).await;
        if matches!(
            status.state,
            UpdateState::Ready | UpdateState::Failed { .. }
        ) {
            return status;
        }
        assert!(tokio::time::Instant::now() < deadline, "{status:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn set_language(client: &Client, language: LanguagePreference) {
    client
        .call::<method::PrefsUpdate>(PreferencesPatch {
            language: Some(language),
            ..PreferencesPatch::default()
        })
        .await
        .unwrap();
}

fn updates_folder(daemon: &TestDaemon) -> std::path::PathBuf {
    daemon.paths.data_dir().join("updates")
}

/// The reason a check could not say what is newest.
fn reason(status: &UpdateStatus) -> (ErrorCode, Option<String>) {
    let UpdateState::Failed { error } = &status.state else {
        panic!("{status:?}")
    };
    assert_eq!(error.param("stage"), Some("check"));
    (error.code, error.param("reason").map(str::to_owned))
}

#[tokio::test]
async fn finds_downloads_and_verifies_the_newest_release() {
    let Setup {
        github,
        daemon,
        client,
        ..
    } = setup().await;
    let initial = status(&client).await;
    assert_eq!(initial.current, cm_proto::VERSION);
    let bytes = release_bytes(1);
    github.publish_app(
        PLATFORM,
        "9.0.0",
        bytes.clone(),
        &[("zh-TW", "啟動更快"), ("en", "Faster starts")],
    );
    set_language(&client, LanguagePreference::En).await;
    let mut events = client.subscribe(None).await.unwrap();

    let status = check(&client).await;
    assert_eq!(status.state, UpdateState::Available, "{status:?}");
    let latest = status.latest.unwrap();
    assert_eq!(latest.version, "9.0.0");
    assert_eq!(latest.notes, "Faster starts");
    assert_eq!(latest.size, bytes.len() as u64);
    assert!(latest.published_at.is_some());
    assert!(!status.required);
    assert!(status.checked_at.is_some());

    let missing = client.call::<method::UpdateFileGet>(()).await.unwrap_err();
    assert_eq!(missing.code, ErrorCode::NotFound);

    let started = client.call::<method::UpdateDownload>(()).await.unwrap();
    assert!(matches!(
        started.state,
        UpdateState::Downloading { .. } | UpdateState::Ready
    ));
    next_event(
        &mut events,
        |event| matches!(event, Event::UpdateChanged(status) if status.state == UpdateState::Ready),
    )
    .await;
    let file = client.call::<method::UpdateFileGet>(()).await.unwrap();
    assert_eq!(file.version, "9.0.0");
    assert_eq!(file.platform, PLATFORM);
    assert_eq!(std::fs::read(&file.path).unwrap(), bytes);
    assert!(file.path.ends_with("Claude-Manager-9.0.0-macos-arm64.zip"));
    let paths: Vec<_> = github
        .requests()
        .into_iter()
        .filter(|request| request.host == FakeHost::Site)
        .map(|request| request.path)
        .collect();
    assert!(paths.contains(
        &"/fake-owner/claude-manager/releases/latest/download/latest-macos-arm64.json".to_owned()
    ));
    assert!(paths.contains(&"/fake-owner/claude-manager/releases/download/v9.0.0/Claude-Manager-9.0.0-macos-arm64.zip".to_owned()));

    // A later check finds the download already there.
    assert_eq!(check(&client).await.state, UpdateState::Ready);
    daemon.stop().await;
}

#[tokio::test]
async fn the_notes_follow_the_interface_language() {
    let Setup {
        github,
        daemon,
        client,
        ..
    } = setup().await;
    github.publish_app(
        PLATFORM,
        "9.0.0",
        release_bytes(1),
        &[
            ("zh-TW", "啟動更快"),
            ("zh-CN", "启动更快"),
            ("en", "Faster starts"),
        ],
    );
    set_language(&client, LanguagePreference::ZhTw).await;
    assert_eq!(check(&client).await.latest.unwrap().notes, "啟動更快");
    set_language(&client, LanguagePreference::ZhCn).await;
    assert_eq!(status(&client).await.latest.unwrap().notes, "启动更快");
    // Nothing is written in Japanese.
    set_language(&client, LanguagePreference::Ja).await;
    assert_eq!(status(&client).await.latest.unwrap().notes, "Faster starts");
    daemon.stop().await;
}

#[tokio::test]
async fn an_interrupted_download_resumes_from_a_fresh_address() {
    let Setup {
        github,
        daemon,
        client,
        ..
    } = setup().await;
    let bytes = release_bytes(2);
    github.publish_app(PLATFORM, "9.0.0", bytes.clone(), &[]);
    check(&client).await;
    github.cut_next_download(bytes.len() / 3);
    client.call::<method::UpdateDownload>(()).await.unwrap();
    let failed = downloaded(&client).await;
    let UpdateState::Failed { error } = failed.state else {
        panic!("{failed:?}")
    };
    assert_eq!(error.code, ErrorCode::UpdateFailed);

    client.call::<method::UpdateDownload>(()).await.unwrap();
    assert_eq!(downloaded(&client).await.state, UpdateState::Ready);
    let requests = github.requests();
    let ranges = |host| {
        requests
            .iter()
            .filter(|request| request.host == host)
            .filter_map(|request| request.range.clone())
            .collect::<Vec<_>>()
    };
    let range = format!("bytes={}-", bytes.len() / 3);
    // The resume starts again at the site, which hands out a new address.
    assert_eq!(ranges(FakeHost::Site), ranges(FakeHost::Assets));
    assert_eq!(ranges(FakeHost::Assets), [range]);
    // Every address is used once.
    let assets: Vec<_> = requests
        .iter()
        .filter(|request| request.host == FakeHost::Assets)
        .map(|request| request.path.clone())
        .collect();
    let unique: std::collections::BTreeSet<_> = assets.iter().collect();
    assert_eq!(unique.len(), assets.len(), "{assets:?}");
    let file = client.call::<method::UpdateFileGet>(()).await.unwrap();
    assert_eq!(std::fs::read(&file.path).unwrap(), bytes);
    daemon.stop().await;
}

#[tokio::test]
async fn a_pointer_carried_over_to_a_later_release_downloads_its_own_version() {
    let Setup {
        github,
        daemon,
        client,
        ..
    } = setup().await;
    let bytes = release_bytes(13);
    github.publish_app(PLATFORM, "9.0.0", bytes.clone(), &[]);
    // A Windows-only release keeps the Mac's pointer as it was.
    github.publish_app("windows-x64", "9.1.0", release_bytes(14), &[]);
    let pointer = format!("latest-{PLATFORM}.json");
    github.carry_over("v9.0.0", "v9.1.0", &pointer);
    let status = check(&client).await;
    assert_eq!(status.latest.unwrap().version, "9.0.0");
    client.call::<method::UpdateDownload>(()).await.unwrap();
    assert_eq!(downloaded(&client).await.state, UpdateState::Ready);
    let file = client.call::<method::UpdateFileGet>(()).await.unwrap();
    assert_eq!(std::fs::read(&file.path).unwrap(), bytes);
    let site: Vec<_> = github
        .requests()
        .into_iter()
        .filter(|request| request.host == FakeHost::Site)
        .map(|request| request.path)
        .collect();
    assert!(
        site.contains(
            &"/fake-owner/claude-manager/releases/download/v9.1.0/latest-macos-arm64.json"
                .to_owned()
        ),
        "{site:?}"
    );
    assert!(
        site.contains(
            &"/fake-owner/claude-manager/releases/download/v9.0.0/Claude-Manager-9.0.0-macos-arm64.zip"
                .to_owned()
        ),
        "{site:?}"
    );
    daemon.stop().await;
}

#[tokio::test]
async fn a_download_that_differs_from_the_signed_release_is_discarded() {
    let Setup {
        github,
        daemon,
        client,
        ..
    } = setup().await;
    github.publish_app(PLATFORM, "9.0.0", release_bytes(3), &[]);
    check(&client).await;
    github.tamper_next_download();
    client.call::<method::UpdateDownload>(()).await.unwrap();
    let failed = downloaded(&client).await;
    let UpdateState::Failed { error } = failed.state else {
        panic!("{failed:?}")
    };
    assert_eq!(error.code, ErrorCode::UpdateInvalid);
    let leftovers: Vec<_> = walk(&updates_folder(&daemon));
    assert!(
        leftovers
            .iter()
            .all(|path| !path.ends_with(".part") && !path.ends_with(".zip")),
        "{leftovers:?}"
    );
    daemon.stop().await;
}

#[tokio::test]
async fn downloads_are_never_followed_to_another_host() {
    let Setup {
        github,
        daemon,
        client,
        ..
    } = setup().await;
    github.publish_app(PLATFORM, "9.0.0", release_bytes(3), &[]);
    check(&client).await;
    github.redirect_downloads_elsewhere(true);
    client.call::<method::UpdateDownload>(()).await.unwrap();
    let failed = downloaded(&client).await;
    let UpdateState::Failed { error } = failed.state else {
        panic!("{failed:?}")
    };
    assert_eq!(error.code, ErrorCode::UpdateFailed);
    assert!(
        github
            .requests()
            .iter()
            .all(|request| request.host != FakeHost::Elsewhere)
    );
    daemon.stop().await;
}

#[tokio::test]
async fn pointers_signed_with_anything_but_a_release_key_are_refused() {
    let Setup {
        github,
        daemon,
        client,
        ..
    } = setup().await;
    let bytes = release_bytes(4);
    github.upload(
        "v9.0.0",
        &FakeGitHub::app_file_name("9.0.0", PLATFORM),
        bytes.clone(),
    );
    let payload = FakeGitHub::pointer_payload(PLATFORM, "9.0.0", &bytes);
    github.publish_pointer("9.0.0", PLATFORM, &payload, FakeSigner::Other);
    let status = check(&client).await;
    assert!(status.latest.is_none(), "{status:?}");
    assert_eq!(
        reason(&status),
        (ErrorCode::UpdateInvalid, Some("invalid".into()))
    );
    let refused = client.call::<method::UpdateDownload>(()).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotFound);

    // A pointer naming any other file than the release's own is refused too.
    let mut payload = FakeGitHub::pointer_payload(PLATFORM, "9.0.0", &bytes);
    payload["file"] = "Claude-Manager-9.0.0-macos-arm64-extra.zip".into();
    github.publish_pointer("9.0.0", PLATFORM, &payload, FakeSigner::Release);
    assert_eq!(
        reason(&check(&client).await),
        (ErrorCode::UpdateInvalid, Some("invalid".into()))
    );
    daemon.stop().await;
}

#[tokio::test]
async fn a_site_that_cannot_say_fails_quietly() {
    let Setup {
        github,
        daemon,
        client,
        ..
    } = setup().await;
    // No release yet.
    let status = check(&client).await;
    assert!(status.latest.is_none());
    assert_eq!(
        reason(&status),
        (ErrorCode::UpdateFailed, Some("not_published".into()))
    );
    // The latest release has nothing for this platform.
    github.publish_app("windows-x64", "9.0.0", release_bytes(9), &[]);
    assert_eq!(
        reason(&check(&client).await),
        (ErrorCode::UpdateFailed, Some("not_published".into()))
    );
    github.set_failure(Some(FakeGitHubFailure::RateLimited));
    assert_eq!(
        reason(&check(&client).await),
        (ErrorCode::UpdateFailed, Some("rate_limited".into()))
    );
    github.set_failure(Some(FakeGitHubFailure::Unreachable));
    assert_eq!(
        reason(&check(&client).await),
        (ErrorCode::UpdateFailed, Some("unreachable".into()))
    );

    // A release already known stays offered while the site can't be asked.
    github.set_failure(None);
    github.publish_app(PLATFORM, "9.1.0", release_bytes(10), &[]);
    assert_eq!(check(&client).await.state, UpdateState::Available);
    github.set_failure(Some(FakeGitHubFailure::Unreachable));
    let status = check(&client).await;
    assert_eq!(status.state, UpdateState::Available, "{status:?}");
    assert_eq!(status.latest.unwrap().version, "9.1.0");
    daemon.stop().await;
}

#[tokio::test]
async fn updates_come_without_the_account_server() {
    let Setup {
        github,
        server,
        daemon,
        client,
    } = setup().await;
    server.set_unreachable(true);
    github.publish_app(PLATFORM, "9.0.0", release_bytes(11), &[]);
    let status = check(&client).await;
    assert_eq!(status.state, UpdateState::Available, "{status:?}");
    client.call::<method::UpdateDownload>(()).await.unwrap();
    assert_eq!(downloaded(&client).await.state, UpdateState::Ready);
    daemon.stop().await;
}

#[tokio::test]
async fn a_build_without_a_repository_never_looks() {
    let github = FakeGitHub::start().await;
    let server = FakeAccountServer::start().await;
    github.publish_app(PLATFORM, "9.0.0", release_bytes(12), &[]);
    let daemon = launch(ReleaseConfig::disabled(), &server).await;
    let client = daemon.client().await;
    let status = check(&client).await;
    assert_eq!(status.state, UpdateState::Idle);
    assert!(status.latest.is_none());
    assert!(github.requests().is_empty());
    daemon.stop().await;
}

#[tokio::test]
async fn only_the_newest_download_is_kept() {
    let Setup {
        github,
        daemon,
        client,
        ..
    } = setup().await;
    github.publish_app(PLATFORM, "9.0.0", release_bytes(5), &[]);
    check(&client).await;
    client.call::<method::UpdateDownload>(()).await.unwrap();
    assert_eq!(downloaded(&client).await.state, UpdateState::Ready);
    github.publish_app(PLATFORM, "9.1.0", release_bytes(6), &[]);
    let status = check(&client).await;
    assert_eq!(status.latest.unwrap().version, "9.1.0");
    assert_eq!(status.state, UpdateState::Available);
    client.call::<method::UpdateDownload>(()).await.unwrap();
    assert_eq!(downloaded(&client).await.state, UpdateState::Ready);
    let versions: Vec<_> = std::fs::read_dir(updates_folder(&daemon))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(versions, ["9.1.0"]);
    daemon.stop().await;
}

#[tokio::test]
async fn a_minimum_version_makes_the_update_required_and_keeps_new_starts_away() {
    let Setup {
        github,
        server,
        daemon,
        client,
    } = setup().await;
    membership::sign_in(&client, &server, EMAIL).await;
    common::ready_instance(&client, "Work").await;
    github.publish_app(PLATFORM, "9.0.0", release_bytes(7), &[]);
    server.set_minimum(PLATFORM, Some("9.0.0"));
    let status = check(&client).await;
    assert!(status.required);
    assert_eq!(status.minimum_version.as_deref(), Some("9.0.0"));
    assert_eq!(status.latest.unwrap().version, "9.0.0");
    let refused = client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::UpdateRequired);
    assert_eq!(refused.param("minimumVersion"), Some("9.0.0"));

    server.set_minimum(PLATFORM, None);
    assert!(!check(&client).await.required);
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    daemon.stop().await;
}

#[tokio::test]
async fn the_servers_update_required_on_any_request_shows() {
    let Setup {
        server,
        daemon,
        client,
        ..
    } = setup().await;
    server.set_minimum(PLATFORM, Some("9.0.0"));
    let mut events = client.subscribe(None).await.unwrap();
    let refused = client
        .call::<method::AuthSendCode>(cm_proto::SendAuthCode {
            email: EMAIL.into(),
            purpose: cm_proto::AuthPurpose::Login,
            turnstile_token: cm_daemon::auth::fake::TURNSTILE_TOKEN.into(),
        })
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::UpdateRequired);
    assert_eq!(refused.param("minimumVersion"), Some("9.0.0"));
    next_event(
        &mut events,
        |event| matches!(event, Event::UpdateChanged(status) if status.required),
    )
    .await;
    let status = status(&client).await;
    assert_eq!(status.minimum_version.as_deref(), Some("9.0.0"));
    daemon.stop().await;
}

#[tokio::test]
async fn nothing_newer_means_nothing_to_do() {
    let Setup {
        github,
        server,
        daemon,
        client,
    } = setup().await;
    // The account server's own idea of the newest release is not used.
    server.publish_release(PLATFORM, "9.0.0", release_bytes(8), "", false);
    github.publish_app(PLATFORM, cm_proto::VERSION, release_bytes(8), &[]);
    let status = check(&client).await;
    assert!(status.latest.is_none());
    assert_eq!(status.state, UpdateState::Idle);
    let refused = client.call::<method::UpdateDownload>(()).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotFound);
    daemon.stop().await;
}

fn patch_bytes() -> Vec<u8> {
    b"a small patch from this version".to_vec()
}

#[tokio::test]
async fn a_patch_from_this_version_downloads_instead_of_the_whole_release() {
    let Setup {
        github,
        daemon,
        client,
        ..
    } = setup().await;
    let patch = patch_bytes();
    github.publish_app_with_patch(
        PLATFORM,
        "9.0.0",
        release_bytes(15),
        cm_proto::VERSION,
        patch.clone(),
    );
    let status = check(&client).await;
    // The size shown is what downloads.
    assert_eq!(status.latest.unwrap().size, patch.len() as u64);
    client.call::<method::UpdateDownload>(()).await.unwrap();
    assert_eq!(downloaded(&client).await.state, UpdateState::Ready);
    let file = client.call::<method::UpdateFileGet>(()).await.unwrap();
    assert_eq!(file.patch_from.as_deref(), Some(cm_proto::VERSION));
    assert_eq!(std::fs::read(&file.path).unwrap(), patch);
    let name = FakeGitHub::patch_file_name("9.0.0", PLATFORM, cm_proto::VERSION);
    assert!(file.path.ends_with(&name), "{}", file.path);
    let site: Vec<_> = github
        .requests()
        .into_iter()
        .filter(|request| request.host == FakeHost::Site)
        .map(|request| request.path)
        .collect();
    assert!(site.iter().any(|path| path.ends_with(&name)), "{site:?}");
    assert!(!site.iter().any(|path| path.ends_with(".zip")), "{site:?}");
    // A later check finds the patch ready, still a patch.
    assert_eq!(check(&client).await.state, UpdateState::Ready);
    let again = client.call::<method::UpdateFileGet>(()).await.unwrap();
    assert_eq!(again.patch_from.as_deref(), Some(cm_proto::VERSION));
    daemon.stop().await;
}

#[tokio::test]
async fn a_patch_that_fails_to_download_falls_back_to_the_whole_release() {
    let Setup {
        github,
        daemon,
        client,
        ..
    } = setup().await;
    let bytes = release_bytes(16);
    github.publish_app_with_patch(
        PLATFORM,
        "9.0.0",
        bytes.clone(),
        cm_proto::VERSION,
        patch_bytes(),
    );
    check(&client).await;
    github.tamper_next_download();
    client.call::<method::UpdateDownload>(()).await.unwrap();
    let status = downloaded(&client).await;
    assert_eq!(status.state, UpdateState::Ready, "{status:?}");
    assert_eq!(status.latest.unwrap().size, bytes.len() as u64);
    let file = client.call::<method::UpdateFileGet>(()).await.unwrap();
    assert_eq!(file.patch_from, None);
    assert_eq!(std::fs::read(&file.path).unwrap(), bytes);
    let leftovers = walk(&updates_folder(&daemon));
    assert!(
        leftovers.iter().all(|path| !path.contains(".cmpatch")),
        "{leftovers:?}"
    );
    daemon.stop().await;
}

#[tokio::test]
async fn an_interrupted_patch_download_resumes_as_a_patch() {
    let Setup {
        github,
        daemon,
        client,
        ..
    } = setup().await;
    let patch = b"a patch long enough to be cut in the middle of its bytes".to_vec();
    github.publish_app_with_patch(
        PLATFORM,
        "9.0.0",
        release_bytes(19),
        cm_proto::VERSION,
        patch.clone(),
    );
    check(&client).await;
    github.cut_next_download(patch.len() / 2);
    client.call::<method::UpdateDownload>(()).await.unwrap();
    let failed = downloaded(&client).await;
    let UpdateState::Failed { error } = failed.state else {
        panic!("{failed:?}")
    };
    assert_eq!(error.code, ErrorCode::UpdateFailed);
    // Still the patch, and what arrived stays for the resume.
    assert_eq!(failed.latest.unwrap().size, patch.len() as u64);
    let name = FakeGitHub::patch_file_name("9.0.0", PLATFORM, cm_proto::VERSION);
    let partial = format!("{name}.part");
    assert!(
        walk(&updates_folder(&daemon))
            .iter()
            .any(|path| path.ends_with(&partial))
    );
    client.call::<method::UpdateDownload>(()).await.unwrap();
    assert_eq!(downloaded(&client).await.state, UpdateState::Ready);
    let file = client.call::<method::UpdateFileGet>(()).await.unwrap();
    assert_eq!(file.patch_from.as_deref(), Some(cm_proto::VERSION));
    assert_eq!(std::fs::read(&file.path).unwrap(), patch);
    let resumed = format!("bytes={}-", patch.len() / 2);
    assert!(
        github
            .requests()
            .iter()
            .any(|request| request.path.ends_with(&name)
                && request.range.as_deref() == Some(resumed.as_str())),
        "{:?}",
        github.requests()
    );
    let whole = FakeGitHub::app_file_name("9.0.0", PLATFORM);
    assert!(
        !github
            .requests()
            .iter()
            .any(|request| request.path.ends_with(&whole))
    );
    daemon.stop().await;
}

#[tokio::test]
async fn a_patch_the_release_site_lacks_gives_way_to_the_whole_release() {
    let Setup {
        github,
        daemon,
        client,
        ..
    } = setup().await;
    let bytes = release_bytes(20);
    let patch = patch_bytes();
    let name = FakeGitHub::patch_file_name("9.0.0", PLATFORM, cm_proto::VERSION);
    let mut payload = FakeGitHub::pointer_payload(PLATFORM, "9.0.0", &bytes);
    payload["patches"] = serde_json::json!([{
        "from": cm_proto::VERSION,
        "file": name,
        "size": patch.len(),
        "sha256": hex_sha256(&patch),
    }]);
    github.upload(
        "v9.0.0",
        &FakeGitHub::app_file_name("9.0.0", PLATFORM),
        bytes.clone(),
    );
    github.publish_pointer("9.0.0", PLATFORM, &payload, FakeSigner::Release);
    check(&client).await;
    client.call::<method::UpdateDownload>(()).await.unwrap();
    let status = downloaded(&client).await;
    assert_eq!(status.state, UpdateState::Ready, "{status:?}");
    let file = client.call::<method::UpdateFileGet>(()).await.unwrap();
    assert_eq!(file.patch_from, None);
    assert_eq!(std::fs::read(&file.path).unwrap(), bytes);
    daemon.stop().await;
}

fn hex_sha256(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[tokio::test]
async fn a_patch_the_app_cannot_apply_gives_way_to_the_whole_release_once() {
    let Setup {
        github,
        daemon,
        client,
        ..
    } = setup().await;
    let bytes = release_bytes(17);
    github.publish_app_with_patch(
        PLATFORM,
        "9.0.0",
        bytes.clone(),
        cm_proto::VERSION,
        patch_bytes(),
    );
    check(&client).await;
    // Nothing to give up before a patch is ready.
    let early = client
        .call::<method::UpdateWithoutPatch>(())
        .await
        .unwrap_err();
    assert_eq!(early.code, ErrorCode::NotFound);
    client.call::<method::UpdateDownload>(()).await.unwrap();
    assert_eq!(downloaded(&client).await.state, UpdateState::Ready);
    let started = client.call::<method::UpdateWithoutPatch>(()).await.unwrap();
    assert!(
        matches!(
            started.state,
            UpdateState::Downloading { total, .. } if total == bytes.len() as u64
        ) || started.state == UpdateState::Ready,
        "{started:?}"
    );
    let status = downloaded(&client).await;
    assert_eq!(status.state, UpdateState::Ready, "{status:?}");
    let file = client.call::<method::UpdateFileGet>(()).await.unwrap();
    assert_eq!(file.patch_from, None);
    assert_eq!(std::fs::read(&file.path).unwrap(), bytes);
    let again = client
        .call::<method::UpdateWithoutPatch>(())
        .await
        .unwrap_err();
    assert_eq!(again.code, ErrorCode::NotFound);
    // A later check keeps the whole release.
    assert_eq!(check(&client).await.state, UpdateState::Ready);
    let file = client.call::<method::UpdateFileGet>(()).await.unwrap();
    assert_eq!(file.patch_from, None);
    daemon.stop().await;
}

#[tokio::test]
async fn a_patch_from_another_version_is_never_downloaded() {
    let Setup {
        github,
        daemon,
        client,
        ..
    } = setup().await;
    let bytes = release_bytes(18);
    github.publish_app_with_patch(PLATFORM, "9.0.0", bytes.clone(), "0.0.1", patch_bytes());
    assert_eq!(
        check(&client).await.latest.unwrap().size,
        bytes.len() as u64
    );
    client.call::<method::UpdateDownload>(()).await.unwrap();
    assert_eq!(downloaded(&client).await.state, UpdateState::Ready);
    let file = client.call::<method::UpdateFileGet>(()).await.unwrap();
    assert_eq!(file.patch_from, None);
    assert_eq!(std::fs::read(&file.path).unwrap(), bytes);
    daemon.stop().await;
}

fn walk(folder: &std::path::Path) -> Vec<String> {
    let mut found = Vec::new();
    if let Ok(entries) = std::fs::read_dir(folder) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                found.extend(walk(&path));
            } else {
                found.push(path.to_string_lossy().into_owned());
            }
        }
    }
    found
}
