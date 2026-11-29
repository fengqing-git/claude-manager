use super::*;
use std::time::Duration;
use tokio::io::AsyncReadExt;

fn session(endpoint: Endpoint) -> Arc<Session> {
    let roots = Arc::new(SharedRoots::default());
    let task = tokio::spawn(windows_filesystem(endpoint.clone(), roots.clone()));
    Arc::new(Session {
        endpoint,
        roots,
        task: Mutex::new(Some(task)),
    })
}

#[tokio::test(start_paused = true)]
async fn windows_filesystem_accepts_a_guest_after_the_first_handshake_timeout() {
    let (host_io, guest_io) = tokio::io::duplex(4096);
    let (host, _) = Endpoint::start(host_io, Role::Host, "instance-1").unwrap();
    let session = session(host);
    tokio::task::yield_now().await;
    tokio::time::advance(Duration::from_secs(31)).await;
    tokio::task::yield_now().await;
    assert!(
        !session.task.lock().unwrap().as_ref().unwrap().is_finished(),
        "the first HELLO timeout must not close the management endpoint"
    );

    let (guest, mut incoming) = Endpoint::start(guest_io, Role::Guest, "instance-1").unwrap();
    let request = tokio::time::timeout(Duration::from_secs(1), incoming.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(request.service, Service::Filesystem);
    assert!(session.endpoint.ready().await.is_ok());

    drop(session);
    tokio::time::timeout(Duration::from_secs(1), guest.closed())
        .await
        .unwrap();
    guest.close();
}

#[tokio::test(start_paused = true)]
async fn windows_filesystem_does_not_retry_a_fatal_handshake() {
    let (host_io, guest_io) = tokio::io::duplex(4096);
    let (host, _) = Endpoint::start(host_io, Role::Host, "instance-1").unwrap();
    let session = session(host);
    let (guest, _) = Endpoint::start(guest_io, Role::Guest, "another-instance").unwrap();
    let task = session.task.lock().unwrap().take().unwrap();
    tokio::time::timeout(Duration::from_secs(1), task)
        .await
        .expect("an identity failure must not wait for another HELLO timeout")
        .unwrap();
    assert!(session.endpoint.ready().await.is_err());
    guest.close();
}

#[tokio::test(start_paused = true)]
async fn dropping_a_windows_session_closes_a_pending_handshake() {
    let (host_io, mut guest_io) = tokio::io::duplex(4096);
    let (host, _) = Endpoint::start(host_io, Role::Host, "instance-1").unwrap();
    let session = session(host);
    tokio::task::yield_now().await;
    tokio::time::advance(Duration::from_secs(31)).await;
    tokio::task::yield_now().await;
    drop(session);

    let mut bytes = Vec::new();
    tokio::time::timeout(Duration::from_secs(1), guest_io.read_to_end(&mut bytes))
        .await
        .expect("dropping a session must release the transport")
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn dropping_an_unpolled_windows_session_closes_the_transport() {
    let (host_io, mut guest_io) = tokio::io::duplex(4096);
    let (host, _) = Endpoint::start(host_io, Role::Host, "instance-1").unwrap();
    drop(session(host));

    let mut bytes = Vec::new();
    tokio::time::timeout(Duration::from_secs(1), guest_io.read_to_end(&mut bytes))
        .await
        .expect("the endpoint guard must exist before its task is polled")
        .unwrap();
}
