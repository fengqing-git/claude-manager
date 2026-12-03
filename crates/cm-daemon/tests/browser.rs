#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_model::InstanceId;
use cm_proto::method;
use cm_proto::{
    BrowserState, BrowserUnavailableReason, DeleteInstance, ErrorCode, Event, InstanceState,
    InstanceTarget, OpenBrowser, StopInstance,
};
use common::real::RealDaemon;
use common::{create_instance, next_event};

#[tokio::test]
async fn browser_rpc_is_connected_without_booting_linux_or_opening_the_network() {
    let daemon = RealDaemon::start_with(false).await;
    let client = daemon.client().await;
    let proxy = daemon.proxy(&client, "Browser proxy").await;
    let first = create_instance(&client, "One", Some(proxy)).await;
    let second = create_instance(&client, "Two", Some(proxy)).await;
    let mut events = client
        .subscribe(Some(first.instance.id.to_string()))
        .await
        .unwrap();
    let before = daemon.socks.connects().len();
    let status = client
        .call::<method::BrowserOpen>(OpenBrowser {
            instance: first.instance.id,
            url: None,
        })
        .await
        .unwrap();
    assert_eq!(status.state, BrowserState::Blocked);
    assert!(matches!(
        status.unavailable,
        Some(
            BrowserUnavailableReason::CoreMissing
                | BrowserUnavailableReason::IsolationUnavailable
                | BrowserUnavailableReason::UnsupportedPlatform
        )
    ));
    let event = next_event(&mut events, |event| {
        matches!(event, Event::BrowserStatus(_))
    })
    .await;
    assert!(matches!(event, Event::BrowserStatus(changed) if changed == status));
    let snapshot = client.call::<method::SystemSnapshot>(()).await.unwrap();
    assert_eq!(
        snapshot
            .browsers
            .iter()
            .find(|item| item.instance == first.instance.id),
        Some(&status)
    );
    assert!(
        snapshot
            .browsers
            .iter()
            .any(|item| item.instance == second.instance.id && item.state == BrowserState::Stopped)
    );
    assert!(
        snapshot
            .instances
            .iter()
            .all(|view| view.status.state == InstanceState::Stopped)
    );
    assert_eq!(daemon.hypervisor.launches(), 0);
    assert_eq!(daemon.socks.connects().len(), before);
    let stopped = client
        .call::<method::BrowserClose>(InstanceTarget {
            instance: first.instance.id.to_string(),
        })
        .await
        .unwrap();
    assert_eq!(stopped.state, BrowserState::Stopped);
    assert_eq!(
        client
            .call::<method::BrowserStatusGet>(InstanceTarget {
                instance: first.instance.id.to_string()
            })
            .await
            .unwrap(),
        stopped
    );
    daemon.stop().await;
}

#[tokio::test]
async fn invalid_pages_and_unknown_accounts_never_launch_or_leak_into_snapshots() {
    let daemon = common::TestDaemon::start_with_host_browser().await;
    let client = daemon.client().await;
    let instance = create_instance(&client, "One", None).await.instance;
    let result = client
        .call::<method::BrowserOpen>(OpenBrowser {
            instance: instance.id,
            url: Some("file:///private/secret".into()),
        })
        .await
        .unwrap_err();
    assert_eq!(result.code, ErrorCode::InvalidRequest);
    assert!(!result.to_string().contains("private/secret"));
    let unknown = client
        .call::<method::BrowserOpen>(OpenBrowser {
            instance: InstanceId::generate(),
            url: None,
        })
        .await
        .unwrap_err();
    assert_eq!(unknown.code, ErrorCode::NotFound);
    let status = client
        .call::<method::BrowserOpen>(OpenBrowser {
            instance: instance.id,
            url: None,
        })
        .await
        .unwrap();
    assert_eq!(
        status.unavailable,
        Some(BrowserUnavailableReason::ProxyUnavailable)
    );
    client
        .call::<method::InstanceStop>(StopInstance {
            instance: instance.id.to_string(),
            force: false,
        })
        .await
        .unwrap();
    assert_eq!(
        client
            .call::<method::BrowserStatusGet>(InstanceTarget {
                instance: instance.id.to_string()
            })
            .await
            .unwrap()
            .state,
        BrowserState::Stopped
    );
    client
        .call::<method::InstanceDelete>(DeleteInstance {
            id: instance.id,
            confirm: instance.slot.command(),
            delete_proxy: false,
        })
        .await
        .unwrap();
    let snapshot = client.call::<method::SystemSnapshot>(()).await.unwrap();
    assert!(snapshot.browsers.is_empty());
    daemon.stop().await;
}
