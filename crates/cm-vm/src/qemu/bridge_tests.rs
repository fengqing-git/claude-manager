use super::*;
use crate::{GuestOwner, MacAddress, NicSpec, ShareKey, SharedDir};
use cm_guest_bridge::mux::Stream;
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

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

/// One SFTP request, or the version packet that comes first; the kind of the reply.
async fn sftp(stream: &mut Stream, request: &[u8]) -> u8 {
    stream.write_u32(request.len() as u32).await.unwrap();
    stream.write_all(request).await.unwrap();
    let mut reply = vec![0; stream.read_u32().await.unwrap() as usize];
    stream.read_exact(&mut reply).await.unwrap();
    reply[0]
}

/// Linux mounts its shared folders while it boots, before SSH has shown whose it is.
#[tokio::test]
async fn a_guest_finds_its_folders_once_it_is_admitted() {
    const VERSION: u8 = 2;
    const REFUSED: u8 = 101;
    const ATTRIBUTES: u8 = 105;
    let folder = tempfile::tempdir().unwrap();
    let share = SharedDir::folder(folder.path().canonicalize().unwrap(), false);
    let spec = VmSpec {
        id: "instance-1".into(),
        cpus: 2,
        memory_mib: 2048,
        root_disk: PathBuf::from("disk.img"),
        seed_disk: PathBuf::from("seed.img"),
        state_dir: PathBuf::from("vm"),
        hardware: None,
        guest_owner: GuestOwner {
            uid: 1000,
            gid: 1000,
        },
        shares: ShareSet([(ShareKey::new("p").unwrap(), share)].into()),
        nics: vec![NicSpec {
            mac: MacAddress::for_instance("instance-1"),
            mtu: NicSpec::DEFAULT_MTU,
        }],
        hidden: Vec::new(),
        seed_identity: None,
    };
    let helper = PinnedFile {
        path: PathBuf::from("bridge"),
        sha256: [0; 32],
    };
    let (host_io, guest_io) = tokio::io::duplex(4096);
    let services = SerialBridge::new(helper, Vec::new())
        .attach(&spec, GuestStream::new(host_io))
        .await
        .unwrap();
    services.shares.apply(&spec.shares).await.unwrap();

    let (_guest, mut incoming) = Endpoint::start(guest_io, Role::Guest, &spec.id).unwrap();
    let mut files = incoming.recv().await.unwrap().stream;
    assert_eq!(sftp(&mut files, &[1, 0, 0, 0, 3]).await, VERSION);
    let stat = [17, 0, 0, 0, 1, 0, 0, 0, 2, b'/', b'p'];
    assert_eq!(sftp(&mut files, &stat).await, REFUSED);
    services.shares.admit_guest();
    assert_eq!(sftp(&mut files, &stat).await, ATTRIBUTES);
}
