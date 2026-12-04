//! A release published on GitHub Releases (`docs/release.md`): the daemon reads its signed
//! pointer, downloads it through GitHub's redirect and verifies it with the release keys the
//! test names. Only the published version must be newer than this build's. Run by hand after
//! publishing; it is the one test that talks to GitHub itself.
//!
//! ```text
//! CM_TEST_UPDATE_REPO=zoefix/claude-manager CM_TEST_RELEASE_VERSION=0.1.53 \
//!   CM_TEST_RELEASE_KEYS="<keyId> <public key>" \
//!   cargo test -p cm-daemon --features fake --test updates_real -- --ignored --nocapture
//! ```
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use cm_daemon::{Endpoints, Options, ReleaseConfig, RuntimeChoice, SigningKeys};
use cm_proto::method;
use cm_proto::{UpdateState, UpdateStatus};
use common::{TestDaemon, fast_timing, test_shortcuts};
use tempfile::TempDir;

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

async fn daemon() -> TestDaemon {
    let dir = TempDir::new().unwrap();
    let shortcuts = test_shortcuts(dir.path(), "/bin/zsh");
    let home = shortcuts.home.clone();
    let keys = SigningKeys::parse(&env("CM_TEST_RELEASE_KEYS")).unwrap();
    let releases = ReleaseConfig::new("https://github.com", &env("CM_TEST_UPDATE_REPO"), keys)
        .unwrap()
        .with_asset_origins(&[
            "https://release-assets.githubusercontent.com",
            "https://objects.githubusercontent.com",
        ])
        .unwrap();
    TestDaemon::launch_with(dir, |paths, secrets, open_app| Options {
        paths: paths.clone(),
        runtime: RuntimeChoice::Fake,
        secrets,
        home,
        timing: fast_timing(),
        shortcuts,
        endpoints: Endpoints {
            releases,
            ..Endpoints::unchecked()
        },
        open_app,
        guest_browser: cm_daemon::GuestBrowserChoice::Always,
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "talks to GitHub; needs a published release newer than this build"]
async fn a_published_release_downloads_and_verifies() {
    let version = env("CM_TEST_RELEASE_VERSION");
    let daemon = daemon().await;
    let client = daemon.client().await;

    let status = client.call::<method::UpdateCheck>(()).await.unwrap();
    println!("checked: {status:?}");
    let latest = status.latest.clone().unwrap();
    assert_eq!(latest.version, version);
    assert_eq!(status.state, UpdateState::Available);

    client.call::<method::UpdateDownload>(()).await.unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(600);
    let finished: UpdateStatus = loop {
        let status = client.call::<method::UpdateStatusGet>(()).await.unwrap();
        if matches!(
            status.state,
            UpdateState::Ready | UpdateState::Failed { .. }
        ) {
            break status;
        }
        assert!(tokio::time::Instant::now() < deadline, "{status:?}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    assert_eq!(finished.state, UpdateState::Ready, "{finished:?}");
    let file = client.call::<method::UpdateFileGet>(()).await.unwrap();
    println!("downloaded: {file:?}");
    assert_eq!(file.version, version);
    assert_eq!(std::fs::metadata(&file.path).unwrap().len(), latest.size);
    daemon.stop().await;
}
