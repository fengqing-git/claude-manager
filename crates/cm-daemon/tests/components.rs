//! Installing, cancelling, and removing the Linux base image this build pins, from the signed
//! component list of its release on a stand-in for GitHub Releases (no sign-in needed), and
//! starting an account that needs it first.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_daemon::Endpoints;
use cm_daemon::auth::fake::{FakeGitHub, FakeHost, FakeSigner};
use cm_proto::method;
use cm_proto::{
    BootPhase, ComponentId, ComponentState, ComponentTarget, ErrorCode, Event, InstallComponent,
    InstanceState, StartInstance,
};
use common::images::ImageSite;
use common::real::{RealDaemon, exit_ip_service};
use common::{create_instance, next_event};

fn install_linux() -> InstallComponent {
    InstallComponent {
        id: ComponentId::Linux,
    }
}

const LINUX: ComponentTarget = ComponentTarget {
    id: ComponentId::Linux,
};

/// A daemon, nobody signed in, that installs Linux from `github`.
async fn daemon_with(github: &FakeGitHub) -> RealDaemon {
    RealDaemon::start_with_endpoints(
        false,
        Endpoints {
            exit_ip: exit_ip_service(),
            releases: github.config(),
            ..Endpoints::unchecked()
        },
    )
    .await
}

/// Installs Linux and waits for the install to end.
async fn install_to_the_end(daemon: &RealDaemon) -> cm_proto::ComponentInfo {
    let client = daemon.client().await;
    let mut events = client.subscribe(None).await.unwrap();
    client
        .call::<method::ComponentsInstall>(install_linux())
        .await
        .unwrap();
    let Event::ComponentChanged(info) = next_event(
        &mut events,
        |event| matches!(event, Event::ComponentChanged(info) if !info.state.is_busy()),
    )
    .await
    else {
        unreachable!()
    };
    info
}

#[tokio::test]
async fn installs_the_linux_image_reporting_progress() {
    let site = ImageSite::start().await;
    let daemon = daemon_with(&site.github).await;
    let client = daemon.client().await;
    let listed = client.call::<method::ComponentsList>(()).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].state, ComponentState::NotInstalled);
    assert_eq!(listed[0].version, None);

    let mut events = client.subscribe(None).await.unwrap();
    let started = client
        .call::<method::ComponentsInstall>(install_linux())
        .await
        .unwrap();
    assert!(started.state.is_busy(), "{started:?}");
    let mut seen = Vec::new();
    let installed = loop {
        let Event::ComponentChanged(info) = next_event(&mut events, |event| {
            matches!(event, Event::ComponentChanged(_))
        })
        .await
        else {
            unreachable!()
        };
        let kind = std::mem::discriminant(&info.state);
        if seen.last() != Some(&kind) {
            seen.push(kind);
        }
        if !info.state.is_busy() {
            break info;
        }
    };
    assert_eq!(installed.state, ComponentState::Installed);
    assert_eq!(installed.version.as_deref(), Some(site.version.as_str()));
    assert!(installed.size_mib.is_some());
    assert!(
        seen.len() >= 3,
        "resolving, downloading, extracting: {seen:?}"
    );
    let current = daemon.daemon.paths.components_dir().join("linux/current");
    assert_eq!(
        std::fs::read_to_string(current).unwrap().trim(),
        site.version
    );
    let release = format!(
        "/fake-owner/claude-manager/releases/download/linux-image-{}",
        site.version
    );
    let paths: Vec<_> = site
        .github
        .requests()
        .into_iter()
        .filter(|request| request.host == FakeHost::Site && request.path.starts_with(&release))
        .map(|request| request.path)
        .collect();
    assert_eq!(
        paths,
        [
            format!("{release}/components-{}.json", common::images::platform()),
            format!("{release}/test-image-{}.tar.xz", site.version),
        ]
    );

    let snapshot = client.call::<method::SystemSnapshot>(()).await.unwrap();
    assert_eq!(snapshot.components, [installed]);
    daemon.stop().await;
}

#[tokio::test]
async fn cancelling_keeps_the_partial_download_for_later() {
    let site = ImageSite::start().await;
    site.github.stall_downloads(true);
    let daemon = daemon_with(&site.github).await;
    let client = daemon.client().await;
    let mut events = client.subscribe(None).await.unwrap();
    client
        .call::<method::ComponentsInstall>(install_linux())
        .await
        .unwrap();
    next_event(&mut events, |event| {
        matches!(event, Event::ComponentChanged(info)
            if matches!(info.state, ComponentState::Downloading { .. }))
    })
    .await;
    let busy = client
        .call::<method::ComponentsRemove>(LINUX)
        .await
        .unwrap_err();
    assert_eq!(busy.code, ErrorCode::Busy);

    let cancelled = client
        .call::<method::ComponentsCancel>(LINUX)
        .await
        .unwrap();
    assert_eq!(cancelled.state, ComponentState::NotInstalled);
    let partial = daemon
        .daemon
        .paths
        .downloads_dir()
        .join(format!("{}.tar.xz.part", site.version));
    assert!(partial.exists());

    // The next install resumes and finishes.
    site.github.stall_downloads(false);
    client
        .call::<method::ComponentsInstall>(install_linux())
        .await
        .unwrap();
    next_event(&mut events, |event| {
        matches!(event, Event::ComponentChanged(info) if info.state == ComponentState::Installed)
    })
    .await;
    assert!(!partial.exists());

    let removed = client
        .call::<method::ComponentsRemove>(LINUX)
        .await
        .unwrap();
    assert_eq!(removed.state, ComponentState::NotInstalled);
    assert_eq!(removed.version, None);
    let linux = daemon.daemon.paths.components_dir().join("linux");
    assert_eq!(std::fs::read_dir(linux).unwrap().count(), 0);
    daemon.stop().await;
}

#[tokio::test]
async fn starting_without_the_image_installs_it_first() {
    let site = ImageSite::start().await;
    let daemon = daemon_with(&site.github).await;
    let client = daemon.client().await;
    let proxy = daemon.proxy(&client, "local").await;
    let view = create_instance(&client, "Work", Some(proxy)).await;
    let id = view.instance.id;
    let mut events = client.subscribe(None).await.unwrap();
    let status = client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    assert_eq!(status.state, InstanceState::Running);
    let mut phases = Vec::new();
    loop {
        let event = next_event(&mut events, |event| event.instance() == Some(id)).await;
        if let Event::InstanceStatus(change) = event {
            match change.status.state {
                InstanceState::Starting { phase } if phases.last() != Some(&phase) => {
                    phases.push(phase);
                }
                InstanceState::Running => break,
                _ => {}
            }
        }
    }
    assert_eq!(
        phases[..3],
        [
            BootPhase::WaitingForDownload,
            BootPhase::CheckingProxy,
            BootPhase::PreparingDisk,
        ]
    );
    let components = client.call::<method::ComponentsList>(()).await.unwrap();
    assert_eq!(components[0].state, ComponentState::Installed);
    daemon.stop().await;
}

#[tokio::test]
async fn an_image_that_is_not_published_fails_to_install() {
    let github = FakeGitHub::start().await;
    let daemon = daemon_with(&github).await;
    let failed = install_to_the_end(&daemon).await;
    let ComponentState::Failed { error } = failed.state else {
        panic!("{failed:?}")
    };
    assert_eq!(error.code, ErrorCode::DownloadFailed);
    assert_eq!(error.param("component"), Some("Linux"));
    daemon.stop().await;
}

#[tokio::test]
async fn a_list_signed_with_another_key_installs_nothing() {
    let site = ImageSite::signed_by(FakeSigner::Other).await;
    let daemon = daemon_with(&site.github).await;
    let failed = install_to_the_end(&daemon).await;
    let ComponentState::Failed { error } = failed.state else {
        panic!("{failed:?}")
    };
    assert_eq!(error.code, ErrorCode::DownloadFailed);
    // The archive is never asked for.
    assert!(
        site.github
            .requests()
            .iter()
            .all(|request| !request.path.ends_with(".tar.xz"))
    );
    daemon.stop().await;
}

#[tokio::test]
async fn downloads_are_never_followed_to_another_host() {
    let site = ImageSite::start().await;
    site.github.redirect_downloads_elsewhere(true);
    let daemon = daemon_with(&site.github).await;
    let failed = install_to_the_end(&daemon).await;
    assert!(
        matches!(failed.state, ComponentState::Failed { .. }),
        "{failed:?}"
    );
    assert!(
        site.github
            .requests()
            .iter()
            .all(|request| request.host != FakeHost::Elsewhere)
    );
    daemon.stop().await;
}
