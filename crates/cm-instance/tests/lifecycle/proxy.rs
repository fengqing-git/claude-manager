//! The account's proxy: Linux never starts without one, and taking it away cuts the network
//! but leaves Linux running.

use cm_instance::testing::MockSocks;
use cm_instance::{InstanceError, StopMode};

use crate::fixture::{Fixture, proxy_at, refusing_socks};

const SERVFAIL: u8 = 2;

#[tokio::test]
async fn linux_never_starts_without_a_proxy() {
    let fixture = Fixture::with(|spec| spec.proxy = None).created().await;
    assert!(!fixture.runtime.net().has_proxy());

    let error = fixture.runtime.ensure_ready().await.unwrap_err();
    assert!(matches!(error, InstanceError::NoProxy), "{error:?}");
    assert_eq!(fixture.hypervisor.launches(), 0);
    let exit_ip = fixture.runtime.check_exit_ip().await.unwrap_err();
    assert!(matches!(exit_ip, InstanceError::NoProxy), "{exit_ip:?}");

    fixture
        .runtime
        .set_proxy(proxy_at(refusing_socks()))
        .await
        .unwrap();
    fixture.runtime.ensure_ready().await.unwrap();
    assert_eq!(fixture.hypervisor.launches(), 1);
}

#[tokio::test]
async fn taking_the_proxy_away_cuts_the_network_but_not_linux() {
    let socks = MockSocks::start().await;
    let proxy = socks.proxy();
    let fixture = Fixture::with(|spec| spec.proxy = Some(proxy)).ready().await;
    let vm = fixture.hypervisor.last_vm();
    assert!(vm.ask_dns("example.com").await.is_some());
    let asked = socks.connects();
    assert!(asked.iter().any(|connect| connect.port == 53), "{asked:?}");

    fixture.runtime.clear_proxy();
    assert!(!fixture.runtime.net().has_proxy());
    assert_eq!(vm.ask_dns("example.org").await, Some(SERVFAIL));
    assert_eq!(
        socks.connects(),
        asked,
        "nothing was dialed without a proxy"
    );
    assert!(fixture.state().is_ready());
    assert!(!vm.is_stopped());

    fixture.runtime.stop(StopMode::Graceful).await.unwrap();
    let error = fixture.runtime.ensure_ready().await.unwrap_err();
    assert!(matches!(error, InstanceError::NoProxy), "{error:?}");
    assert_eq!(fixture.hypervisor.launches(), 1);
}

#[tokio::test]
async fn tcp_service_access_never_contacts_a_replacement_vm_generation() {
    use std::net::Ipv4Addr;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let fixture = Fixture::new().created().await;
    assert_eq!(fixture.runtime.tcp_generation(), None);
    assert!(
        fixture
            .runtime
            .open_tcp_for_generation(1, 3000)
            .await
            .is_err()
    );
    assert_eq!(fixture.hypervisor.launches(), 0);
    fixture.runtime.ensure_ready().await.unwrap();
    let first = fixture.runtime.tcp_generation().unwrap();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    fixture
        .hypervisor
        .last_vm()
        .os
        .lock()
        .unwrap()
        .tcp_services
        .insert(3000, address);
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        stream.write_all(b"first-generation").await.unwrap();
    });
    let mut stream = fixture
        .runtime
        .open_tcp_for_generation(first, 3000)
        .await
        .unwrap();
    let mut received = [0; 16];
    stream.read_exact(&mut received).await.unwrap();
    assert_eq!(&received, b"first-generation");
    drop(stream);
    server.await.unwrap();
    fixture.runtime.stop(StopMode::Graceful).await.unwrap();
    assert!(
        fixture
            .runtime
            .open_tcp_for_generation(first, 3000)
            .await
            .is_err()
    );
    fixture.runtime.ensure_ready().await.unwrap();
    let second = fixture.runtime.tcp_generation().unwrap();
    assert_ne!(first, second);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    fixture
        .hypervisor
        .last_vm()
        .os
        .lock()
        .unwrap()
        .tcp_services
        .insert(3000, listener.local_addr().unwrap());
    assert!(
        fixture
            .runtime
            .open_tcp_for_generation(first, 3000)
            .await
            .is_err()
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(100), listener.accept())
            .await
            .is_err()
    );
    let opening = fixture.runtime.open_tcp_for_generation(second, 3000);
    let accepting = listener.accept();
    let (stream, accepted) = tokio::time::timeout(Duration::from_secs(2), async {
        tokio::join!(opening, accepting)
    })
    .await
    .unwrap();
    drop(stream.unwrap());
    drop(accepted.unwrap());
    fixture.runtime.stop(StopMode::Graceful).await.unwrap();
}
