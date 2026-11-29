#![allow(clippy::unwrap_used)]

#[path = "ack_tests.rs"]
mod acknowledgment;
#[path = "fence_tests.rs"]
mod fencing;
#[path = "network_tests.rs"]
mod network;

use std::sync::atomic::{AtomicUsize, Ordering};

use cm_model::{
    BrowserLocalServiceTarget as Target, Environment, InstanceId, InstanceName, Locale, Resources,
    Timezone,
};
use cm_store::{BrowserLocalServiceRecord, NewInstanceRecord, Store};
use jiff::Timestamp;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::sync::{Notify, mpsc};

use super::connect::{Connector, Opened};
use super::*;

fn create_account(store: &mut Store, name: &str) -> InstanceId {
    store
        .create_instance(NewInstanceRecord {
            id: InstanceId::generate(),
            name: InstanceName::parse(name).unwrap(),
            color: None,
            proxy_id: None,
            environment: Environment {
                timezone: Timezone::utc(),
                locale: Locale::parse("en_US.UTF-8").unwrap(),
            },
            resources: Resources::DEFAULT,
            hardware: cm_model::HardwareProfile::default(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            created_at: Timestamp::UNIX_EPOCH,
        })
        .unwrap()
        .id
}

fn fixture() -> (Arc<LocalServices>, InstanceId, InstanceId) {
    let mut store = Store::open_in_memory().unwrap();
    let first = create_account(&mut store, "First");
    let second = create_account(&mut store, "Second");
    (
        LocalServices::new(StoreHandle::new(store), CancellationToken::new()),
        first,
        second,
    )
}

fn endpoint(target: Target, port: u16) -> Endpoint {
    Endpoint { target, port }
}

async fn permit(
    service: &LocalServices,
    instance: InstanceId,
    destination: Endpoint,
    enabled: bool,
) {
    service
        .set(BrowserLocalServiceRecord {
            instance,
            target: destination.target,
            port: destination.port,
            enabled,
        })
        .await
        .unwrap();
}

struct Channels {
    peers: mpsc::UnboundedSender<(Endpoint, DuplexStream)>,
    calls: AtomicUsize,
}

#[async_trait::async_trait]
impl Connector for Channels {
    async fn open(&self, destination: Endpoint) -> io::Result<Opened> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let (stream, peer) = tokio::io::duplex(1024);
        self.peers.send((destination, peer)).unwrap();
        Ok(Opened {
            stream: Box::new(stream),
            activity: None,
        })
    }
}

fn access(
    service: &Arc<LocalServices>,
    instance: InstanceId,
) -> (
    Access,
    Arc<Channels>,
    mpsc::UnboundedReceiver<(Endpoint, DuplexStream)>,
) {
    let (sender, receiver) = mpsc::unbounded_channel();
    let connector = Arc::new(Channels {
        peers: sender,
        calls: AtomicUsize::new(0),
    });
    (
        Access::with_connector(Arc::clone(service), instance, connector.clone()),
        connector,
        receiver,
    )
}

#[tokio::test]
async fn no_core_opt_in_or_destination_permission_is_implicit() {
    assert_eq!(CoreGate::default(), CoreGate::Disabled);
    assert_eq!(CoreGate::from_manifest_version(0), CoreGate::Disabled);
    assert_eq!(CoreGate::from_manifest_version(2), CoreGate::Disabled);
    assert_eq!(
        CoreGate::from_manifest_version(1),
        CoreGate::RequestContextV1
    );
    let (service, first, _) = fixture();
    let (access, connector, _) = access(&service, first);
    let destination = endpoint(Target::Guest, 3000);
    assert!(
        access
            .check(destination, Source::BrowserNavigation)
            .is_err()
    );
    assert_eq!(
        access.open(destination).await.err().unwrap().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert_eq!(connector.calls.load(Ordering::SeqCst), 0);
    access.close().await.unwrap();
}

#[tokio::test]
async fn both_source_and_top_frame_need_their_own_current_port_permission() {
    let (service, first, second) = fixture();
    let destination = endpoint(Target::Host, 3000);
    let source = endpoint(Target::Guest, 5173);
    let top_frame = endpoint(Target::Guest, 4000);
    permit(&service, first, destination, true).await;
    permit(&service, first, source, true).await;
    permit(&service, second, top_frame, true).await;
    let (access, _, _) = access(&service, first);
    assert!(access.check(destination, Source::BrowserNavigation).is_ok());
    assert!(
        access
            .check(
                destination,
                Source::Local {
                    initiator: source,
                    top_frame
                }
            )
            .is_err()
    );
    permit(&service, first, top_frame, true).await;
    assert!(
        access
            .check(
                destination,
                Source::Local {
                    initiator: source,
                    top_frame
                }
            )
            .is_ok()
    );
    permit(&service, first, source, false).await;
    assert!(
        access
            .check(
                destination,
                Source::Local {
                    initiator: source,
                    top_frame
                }
            )
            .is_err()
    );
    access.close().await.unwrap();
}

#[tokio::test]
async fn account_target_and_port_are_independent_and_never_reach_the_connector_when_denied() {
    let (service, first, second) = fixture();
    let guest = endpoint(Target::Guest, 3000);
    let host = endpoint(Target::Host, 3000);
    permit(&service, first, guest, true).await;
    permit(&service, second, host, true).await;
    let (first_access, first_connector, mut first_peers) = access(&service, first);
    let (second_access, second_connector, mut second_peers) = access(&service, second);
    assert!(first_access.open(host).await.is_err());
    assert!(
        first_access
            .open(endpoint(Target::Guest, 3001))
            .await
            .is_err()
    );
    assert!(second_access.open(guest).await.is_err());
    let mut first_stream = first_access.open(guest).await.unwrap();
    let mut second_stream = second_access.open(host).await.unwrap();
    let (first_destination, mut first_peer) = first_peers.recv().await.unwrap();
    let (second_destination, mut second_peer) = second_peers.recv().await.unwrap();
    assert_eq!(first_destination, guest);
    assert_eq!(second_destination, host);
    first_peer.write_all(b"guest-A").await.unwrap();
    second_peer.write_all(b"host-B").await.unwrap();
    let mut first_bytes = [0; 7];
    let mut second_bytes = [0; 6];
    first_stream.read_exact(&mut first_bytes).await.unwrap();
    second_stream.read_exact(&mut second_bytes).await.unwrap();
    assert_eq!(&first_bytes, b"guest-A");
    assert_eq!(&second_bytes, b"host-B");
    assert_eq!(first_connector.calls.load(Ordering::SeqCst), 1);
    assert_eq!(second_connector.calls.load(Ordering::SeqCst), 1);
    first_access.close().await.unwrap();
    second_access.close().await.unwrap();
}

#[tokio::test]
async fn revoke_drains_its_active_stream_without_closing_another_account() {
    let (service, first, second) = fixture();
    let destination = endpoint(Target::Guest, 3000);
    permit(&service, first, destination, true).await;
    permit(&service, second, destination, true).await;
    let (first_access, _, mut first_peers) = access(&service, first);
    let (second_access, _, mut second_peers) = access(&service, second);
    let mut old = first_access.open(destination).await.unwrap();
    let (_, mut old_peer) = first_peers.recv().await.unwrap();
    let mut other = second_access.open(destination).await.unwrap();
    let (_, mut other_peer) = second_peers.recv().await.unwrap();
    service
        .remove(first, destination.target, destination.port)
        .await
        .unwrap();
    assert_eq!(old.read(&mut [0; 1]).await.unwrap(), 0);
    assert_eq!(old_peer.read(&mut [0; 1]).await.unwrap(), 0);
    assert!(first_access.open(destination).await.is_err());
    other_peer.write_all(b"still-open").await.unwrap();
    let mut message = [0; 10];
    other.read_exact(&mut message).await.unwrap();
    assert_eq!(&message, b"still-open");
    permit(&service, first, destination, true).await;
    let _new = first_access.open(destination).await.unwrap();
    assert_eq!(old.read(&mut [0; 1]).await.unwrap(), 0);
    first_access.close().await.unwrap();
    second_access.close().await.unwrap();
}

struct Pending {
    started: Notify,
}

#[async_trait::async_trait]
impl Connector for Pending {
    async fn open(&self, _: Endpoint) -> io::Result<Opened> {
        self.started.notify_one();
        std::future::pending().await
    }
}

#[tokio::test]
async fn revocation_cancels_a_pending_open_before_acknowledging() {
    let (service, first, _) = fixture();
    let destination = endpoint(Target::Guest, 3000);
    permit(&service, first, destination, true).await;
    let connector = Arc::new(Pending {
        started: Notify::new(),
    });
    let access = Access::with_connector(Arc::clone(&service), first, connector.clone());
    let opening = tokio::spawn({
        let access = access.clone();
        async move { access.open(destination).await.err().unwrap().kind() }
    });
    connector.started.notified().await;
    permit(&service, first, destination, false).await;
    assert_eq!(opening.await.unwrap(), io::ErrorKind::ConnectionAborted);
    access.close().await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn connection_timeout_and_endpoint_eof_release_the_pending_leases() {
    let (service, first, _) = fixture();
    let destination = endpoint(Target::Host, 3000);
    permit(&service, first, destination, true).await;
    let connector = Arc::new(Pending {
        started: Notify::new(),
    });
    let access = Access::with_connector(Arc::clone(&service), first, connector.clone());
    let opening = tokio::spawn({
        let access = access.clone();
        async move { access.open(destination).await.err().unwrap().kind() }
    });
    connector.started.notified().await;
    tokio::time::advance(std::time::Duration::from_secs(5)).await;
    assert_eq!(opening.await.unwrap(), io::ErrorKind::TimedOut);
    let opening = tokio::spawn({
        let access = access.clone();
        async move { access.open(destination).await.err().unwrap().kind() }
    });
    connector.started.notified().await;
    access.close().await.unwrap();
    assert_eq!(opening.await.unwrap(), io::ErrorKind::ConnectionAborted);
    service
        .remove(first, destination.target, destination.port)
        .await
        .unwrap();
}

#[tokio::test]
async fn forgetting_an_account_closes_its_streams_and_reloads_persisted_permissions() {
    let (service, first, _) = fixture();
    let destination = endpoint(Target::Guest, 3000);
    permit(&service, first, destination, true).await;
    let (access, _, mut peers) = access(&service, first);
    let mut stream = access.open(destination).await.unwrap();
    let _peer = peers.recv().await.unwrap();
    service.forget(first).await.unwrap();
    assert_eq!(stream.read(&mut [0; 1]).await.unwrap(), 0);
    assert!(
        access
            .check(destination, Source::BrowserNavigation)
            .is_err()
    );
    access.close().await.unwrap();
}

#[tokio::test]
async fn this_computers_websites_follow_only_their_own_rules() {
    let (service, first, second) = fixture();
    let host = endpoint(Target::Host, 3000);
    let off = endpoint(Target::Host, 3001);
    permit(&service, first, host, true).await;
    permit(&service, first, off, false).await;
    let (first_access, _, _) = access(&service, first);
    let (second_access, _, _) = access(&service, second);
    assert!(first_access.check(host, Source::BrowserNavigation).is_ok());
    assert!(first_access.check(off, Source::BrowserNavigation).is_err());
    assert!(
        second_access
            .check(host, Source::BrowserNavigation)
            .is_err()
    );
    first_access.close().await.unwrap();
    second_access.close().await.unwrap();
}

#[tokio::test]
async fn stored_host_rules_load_with_the_others() {
    let (service, first, _) = fixture();
    let host = endpoint(Target::Host, 3000);
    let guest = endpoint(Target::Guest, 5173);
    permit(&service, first, host, true).await;
    permit(&service, first, guest, true).await;
    service.forget(first).await.unwrap();
    let core = service
        .prepare_core(first, CoreGate::RequestContextV1, CancellationToken::new())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(core.snapshot.host_ports, [3000]);
    assert_eq!(core.snapshot.guest_ports, [5173]);
}
