//! Real SSH channels with explicitly mapped loopback fixtures, never a native VM.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_client::Client;
use cm_proto::{
    NewPortForward, PortForwardState, PortForwardTarget, StartInstance, StopInstance,
    UpdatePortForward, method,
};
use common::real::RealDaemon;
use common::{TestDaemon, WAIT, create_instance};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}
fn rule(account: &str, host: u16, guest: u16) -> NewPortForward {
    NewPortForward {
        instance: account.into(),
        bind_address: "127.0.0.1".into(),
        host_port: host,
        guest_port: guest,
        enabled: true,
    }
}
async fn state(client: &Client, id: &str, expected: PortForwardState) {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let rules = client.call::<method::PortList>(()).await.unwrap();
        if rules
            .iter()
            .any(|rule| rule.id == id && rule.state == expected)
        {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "expected {expected:?}: {rules:?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn offline_rules_are_saved_reject_conflicts_and_never_start_accounts() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    create_instance(&client, "Work", None).await;
    let port = free_port();
    let saved = client
        .call::<method::PortAdd>(rule("Work", port, 3000))
        .await
        .unwrap();
    state(&client, &saved.id, PortForwardState::Stopped).await;
    assert!(TcpStream::connect(("127.0.0.1", port)).await.is_err());
    let duplicate = client
        .call::<method::PortAdd>(rule("Work", port, 3001))
        .await
        .unwrap_err();
    assert_eq!(duplicate.param("reason"), Some("port_in_use"));
    for address in ["0.0.0.0", "8.8.8.8", "::1", "127.0.0.2"] {
        let mut unsafe_rule = rule("Work", free_port(), 3000);
        unsafe_rule.bind_address = address.into();
        assert!(client.call::<method::PortAdd>(unsafe_rule).await.is_err());
    }
    let occupied = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let conflict = client
        .call::<method::PortAdd>(rule("Work", occupied.local_addr().unwrap().port(), 3000))
        .await
        .unwrap_err();
    assert_eq!(conflict.param("reason"), Some("port_in_use"));
    drop(client);
    let directory = daemon.stop().await;
    let daemon = TestDaemon::start_in(directory, common::fast_timing()).await;
    let client = daemon.client().await;
    let rules = client.call::<method::PortList>(()).await.unwrap();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].id, saved.id);
    assert_eq!(rules[0].guest_port, 3000);
    assert!(TcpStream::connect(("127.0.0.1", port)).await.is_err());
    client
        .call::<method::PortRemove>(PortForwardTarget { id: saved.id })
        .await
        .unwrap();
    assert!(
        client
            .call::<method::PortList>(())
            .await
            .unwrap()
            .is_empty()
    );
    daemon.stop().await;
}

#[tokio::test]
async fn ssh_forwarding_preserves_half_close_and_recovers_after_account_restart() {
    let daemon = RealDaemon::start().await;
    let client = daemon.client().await;
    let proxy = daemon.proxy(&client, "Proxy").await;
    create_instance(&client, "Work", Some(proxy)).await;
    let service = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    daemon
        .hypervisor
        .os
        .lock()
        .unwrap()
        .tcp_services
        .insert(3000, service.local_addr().unwrap());
    let port = free_port();
    let saved = client
        .call::<method::PortAdd>(rule("Work", port, 3000))
        .await
        .unwrap();
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    state(&client, &saved.id, PortForwardState::Listening).await;
    let server = tokio::spawn(async move {
        let (mut connection, _) = service.accept().await.unwrap();
        let mut request = Vec::new();
        while !request.ends_with(b"\r\n\r\n") {
            request.push(connection.read_u8().await.unwrap());
            assert!(request.len() <= 1024);
        }
        assert_eq!(request, b"GET /proof HTTP/1.0\r\n\r\n");
        connection
            .write_all(b"HTTP/1.0 200 OK\r\n\r\nfrom Linux fixture")
            .await
            .unwrap();
        connection.shutdown().await.unwrap();
        let mut tail = Vec::new();
        connection.read_to_end(&mut tail).await.unwrap();
        assert!(tail.is_empty());
        service
    });
    let mut connection = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    connection
        .write_all(b"GET /proof HTTP/1.0\r\n\r\n")
        .await
        .unwrap();
    let mut response = String::new();
    tokio::time::timeout(WAIT, connection.read_to_string(&mut response))
        .await
        .unwrap()
        .unwrap();
    assert!(response.ends_with("from Linux fixture"));
    connection.shutdown().await.unwrap();
    drop(connection);
    let service = server.await.unwrap();

    let mut held = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let (_upstream, _) = tokio::time::timeout(WAIT, service.accept())
        .await
        .unwrap()
        .unwrap();
    client
        .call::<method::InstanceStop>(StopInstance {
            instance: "Work".into(),
            force: false,
        })
        .await
        .unwrap();
    state(&client, &saved.id, PortForwardState::Stopped).await;
    let mut byte = [0];
    let ended = tokio::time::timeout(WAIT, held.read(&mut byte))
        .await
        .unwrap();
    assert!(ended.is_err() || ended.unwrap() == 0);
    assert!(TcpStream::connect(("127.0.0.1", port)).await.is_err());
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    state(&client, &saved.id, PortForwardState::Listening).await;
    client
        .call::<method::PortUpdate>(UpdatePortForward {
            id: saved.id.clone(),
            bind_address: saved.bind_address,
            host_port: port,
            guest_port: 3000,
            enabled: false,
        })
        .await
        .unwrap();
    state(&client, &saved.id, PortForwardState::Disabled).await;
    assert!(TcpStream::connect(("127.0.0.1", port)).await.is_err());
    daemon.stop().await;
    assert!(TcpListener::bind(("127.0.0.1", port)).await.is_ok());
}

#[tokio::test]
async fn listeners_do_not_hold_idle_accounts_but_active_connections_do() {
    let daemon = RealDaemon::start().await;
    let client = daemon.client().await;
    let proxy = daemon.proxy(&client, "Proxy").await;
    create_instance(&client, "Work", Some(proxy)).await;
    let service = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    daemon
        .hypervisor
        .os
        .lock()
        .unwrap()
        .tcp_services
        .insert(3000, service.local_addr().unwrap());
    let port = free_port();
    let saved = client
        .call::<method::PortAdd>(rule("Work", port, 3000))
        .await
        .unwrap();
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    state(&client, &saved.id, PortForwardState::Listening).await;
    let incoming = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let (_service_side, _) = tokio::time::timeout(WAIT, service.accept())
        .await
        .unwrap()
        .unwrap();
    client
        .call::<method::PrefsUpdate>(cm_proto::PreferencesPatch {
            idle_stop_minutes: Some(1),
            ..Default::default()
        })
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(
        client
            .call::<method::InstanceGet>(cm_proto::InstanceTarget {
                instance: "Work".into()
            })
            .await
            .unwrap()
            .status
            .state,
        cm_proto::InstanceState::Running
    );
    drop(incoming);
    drop(_service_side);
    state(&client, &saved.id, PortForwardState::Stopped).await;
    assert!(TcpStream::connect(("127.0.0.1", port)).await.is_err());
    daemon.stop().await;
}

#[tokio::test]
async fn encrypted_backups_restore_conflicting_rules_inactive() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    create_instance(&client, "Work", None).await;
    let port = free_port();
    let saved = client
        .call::<method::PortAdd>(rule("Work", port, 3000))
        .await
        .unwrap();
    let backup = daemon.dir.path().join("ports.cm-backup");
    common::backup::create(&client, &backup).await.unwrap();
    let json = common::backup::decrypt(&backup, common::backup::PASSWORD);
    assert_eq!(json["portForwards"][0]["hostPort"], port);
    assert_eq!(json["portForwards"][0]["enabled"], true);
    client
        .call::<method::PortRemove>(PortForwardTarget {
            id: saved.id.clone(),
        })
        .await
        .unwrap();
    let competing = client
        .call::<method::PortAdd>(rule("Work", port, 4000))
        .await
        .unwrap();
    common::backup::restore(&client, &backup).await.unwrap();
    let rules = client.call::<method::PortList>(()).await.unwrap();
    assert_eq!(rules.len(), 2);
    let restored = rules.iter().find(|rule| rule.id == saved.id).unwrap();
    assert!(!restored.enabled);
    assert_eq!(restored.guest_port, 3000);
    assert!(
        rules
            .iter()
            .find(|rule| rule.id == competing.id)
            .unwrap()
            .enabled
    );
    let error = client
        .call::<method::PortUpdate>(UpdatePortForward {
            id: restored.id.clone(),
            bind_address: restored.bind_address.clone(),
            host_port: port,
            guest_port: 3000,
            enabled: true,
        })
        .await
        .unwrap_err();
    assert_eq!(error.param("reason"), Some("port_in_use"));
    assert!(TcpStream::connect(("127.0.0.1", port)).await.is_err());
    daemon.stop().await;
}

#[tokio::test]
async fn a_rule_restored_while_none_are_saved_gets_its_listener() {
    // Without rules the loop that keeps listeners current rests until one is saved. Nothing
    // here lists the rules, which would make the listeners by itself.
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    create_instance(&client, "Work", None).await;
    let saved = client
        .call::<method::PortAdd>(rule("Work", free_port(), 3000))
        .await
        .unwrap();
    let data = daemon.paths.data_dir().to_owned();
    let listeners = || cm_daemon::testing::forwarding_listeners(&data);
    assert_eq!(listeners().await.unwrap(), std::slice::from_ref(&saved.id));
    let backup = daemon.dir.path().join("ports.cm-backup");
    common::backup::create(&client, &backup).await.unwrap();
    client
        .call::<method::PortRemove>(PortForwardTarget {
            id: saved.id.clone(),
        })
        .await
        .unwrap();
    assert!(listeners().await.unwrap().is_empty());
    // Long enough for the loop to find no rules and rest.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    common::backup::restore(&client, &backup).await.unwrap();
    let deadline = tokio::time::Instant::now() + WAIT;
    while listeners().await.unwrap() != std::slice::from_ref(&saved.id) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the restored rule never got a listener"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    daemon.stop().await;
}
