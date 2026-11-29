use std::net::{Ipv4Addr, SocketAddrV4};
use std::time::Duration;

use cm_netstack::{NetConfig, NetStack};
use tokio::net::TcpListener;

use super::*;
use crate::browser::broker::test_proxy;

struct Hosts {
    gated: bool,
    entered: Notify,
    release: Notify,
}

#[async_trait::async_trait]
impl Connector for Hosts {
    async fn open(&self, destination: Endpoint) -> io::Result<Opened> {
        assert_eq!(destination.target, Target::Host);
        if self.gated {
            self.entered.notify_one();
            self.release.notified().await;
        }
        super::super::connect::open_host(destination.port).await
    }
}

fn host_access(service: &Arc<LocalServices>, id: InstanceId, gated: bool) -> (Access, Arc<Hosts>) {
    let host = Arc::new(Hosts {
        gated,
        entered: Notify::new(),
        release: Notify::new(),
    });
    (
        Access::with_connector(Arc::clone(service), id, host.clone()),
        host,
    )
}

#[tokio::test]
async fn source_revocation_fences_old_pending_destinations_without_cutting_other_accounts_or_external()
 {
    tokio::time::timeout(Duration::from_secs(5), revocation_race())
        .await
        .unwrap();
}

async fn revocation_race() {
    let (service, first, second) = fixture();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let destination = endpoint(Target::Host, listener.local_addr().unwrap().port());
    let source = endpoint(Target::Guest, 5173);
    permit(&service, first, source, true).await;
    permit(&service, first, destination, true).await;
    permit(&service, second, destination, true).await;
    let old_revision = lock(&service.state).revision(first);
    let (active, _) = host_access(&service, first, false);
    let mut local_active = active
        .open_revision(destination, old_revision)
        .await
        .unwrap();
    let (mut local_peer, _) = listener.accept().await.unwrap();
    let (other, _) = host_access(&service, second, false);
    let mut other_active = other.open(destination).await.unwrap();
    let (mut other_peer, _) = listener.accept().await.unwrap();
    let socks = test_proxy::Proxy::start().await;
    let external_stack = NetStack::new(NetConfig::new(socks.config()));
    let external_network = external_stack.native();
    let mut external = external_network
        .connect(SocketAddrV4::new(Ipv4Addr::new(93, 184, 216, 34), 443))
        .await
        .unwrap();
    let (pending, gate) = host_access(&service, first, true);
    assert!(
        pending
            .check(
                destination,
                Source::Local {
                    initiator: source,
                    top_frame: source
                }
            )
            .is_ok()
    );
    let opening = tokio::spawn({
        let pending = pending.clone();
        async move { pending.open_revision(destination, old_revision).await }
    });
    gate.entered.notified().await;
    permit(&service, first, source, false).await;
    assert_eq!(
        opening.await.unwrap().err().unwrap().kind(),
        io::ErrorKind::ConnectionAborted
    );
    assert_eq!(local_active.read(&mut [0; 1]).await.unwrap(), 0);
    assert_eq!(local_peer.read(&mut [0; 1]).await.unwrap(), 0);
    gate.release.notify_one();
    assert_eq!(
        pending
            .open_revision(destination, old_revision)
            .await
            .err()
            .unwrap()
            .kind(),
        io::ErrorKind::PermissionDenied
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(50), listener.accept())
            .await
            .is_err()
    );
    assert!(active.check(destination, Source::BrowserNavigation).is_ok());
    assert!(
        active
            .check(
                destination,
                Source::Local {
                    initiator: source,
                    top_frame: source
                }
            )
            .is_err()
    );
    let new_revision = lock(&service.state).revision(first);
    assert!(new_revision > old_revision);
    let mut current = active
        .open_revision(destination, new_revision)
        .await
        .unwrap();
    let (mut current_peer, _) = listener.accept().await.unwrap();
    current.write_all(b"new-policy").await.unwrap();
    let mut bytes = [0; 10];
    current_peer.read_exact(&mut bytes).await.unwrap();
    assert_eq!(&bytes, b"new-policy");
    other_active.write_all(b"other").await.unwrap();
    let mut other_bytes = [0; 5];
    other_peer.read_exact(&mut other_bytes).await.unwrap();
    assert_eq!(&other_bytes, b"other");
    external.write_all(b"external").await.unwrap();
    let mut external_bytes = [0; 8];
    external.read_exact(&mut external_bytes).await.unwrap();
    assert_eq!(&external_bytes, b"external");
    assert_eq!(socks.targets().await.len(), 1);
    drop(external);
    external_network.close().await;
    external_stack.shutdown().await;
    socks.closed().await;
    active.close().await.unwrap();
    other.close().await.unwrap();
    pending.close().await.unwrap();
}

#[tokio::test]
async fn restoring_an_account_id_never_reuses_its_old_policy_revision() {
    let (service, first, _) = fixture();
    let destination = endpoint(Target::Host, 3000);
    permit(&service, first, destination, true).await;
    let before = lock(&service.state).revision(first);
    service.forget(first).await.unwrap();
    let core = service
        .prepare_core(first, CoreGate::RequestContextV1, CancellationToken::new())
        .await
        .unwrap()
        .unwrap();
    assert!(core.snapshot.revision > before);
    let (old, connector, _) = access(&service, first);
    assert_eq!(
        old.open_revision(destination, before)
            .await
            .err()
            .unwrap()
            .kind(),
        io::ErrorKind::PermissionDenied
    );
    assert_eq!(connector.calls.load(Ordering::SeqCst), 0);
    old.close().await.unwrap();
}
