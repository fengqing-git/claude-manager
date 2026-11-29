use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use cm_proto::{InstanceState, PortForwardState};
use cm_store::PortForwardRecord;
use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use super::{SharedStatus, interfaces, set_status};
use crate::instance::InstanceHandle;

pub(super) fn bind(rule: &PortForwardRecord) -> io::Result<TcpListener> {
    let ip = rule
        .bind_address
        .parse::<Ipv4Addr>()
        .map_err(|_| io::Error::other("invalid IPv4 address"))?;
    if ip != Ipv4Addr::LOCALHOST && !ip.is_private() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid binding address",
        ));
    }
    let socket = TcpSocket::new_v4()?;
    #[cfg(unix)]
    let _wildcard_guard = {
        socket.set_reuseaddr(true)?;
        socket.set_reuseport(false)?;
        if rule.host_port == 0 {
            None
        } else {
            // REUSEADDR avoids TIME_WAIT, but macOS lets an exact listener shadow a wildcard.
            // This socket never listens and drops after the exact bind/listen below.
            // The probe may conservatively reject another exclusive exact-IP binding.
            // Local same-user binds can still race this check; it is not a port reservation.
            let guard = TcpSocket::new_v4()?;
            guard.set_reuseaddr(true)?;
            guard.set_reuseport(false)?;
            guard.bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, rule.host_port)))?;
            Some(guard)
        }
    };
    #[cfg(windows)]
    socket.set_reuseaddr(false)?;
    #[cfg(windows)]
    #[allow(unsafe_code)]
    {
        use std::os::windows::io::AsRawSocket;
        use windows_sys::Win32::Networking::WinSock::{
            SO_EXCLUSIVEADDRUSE, SOCKET_ERROR, SOL_SOCKET, WSAGetLastError, setsockopt,
        };
        let exclusive = 1i32;
        // SAFETY: a live socket and a valid i32 option of the documented size are provided.
        let result = unsafe {
            setsockopt(
                socket.as_raw_socket() as _,
                SOL_SOCKET,
                SO_EXCLUSIVEADDRUSE,
                (&exclusive as *const i32).cast(),
                std::mem::size_of::<i32>() as i32,
            )
        };
        if result == SOCKET_ERROR {
            // SAFETY: WSAGetLastError has no pointer arguments.
            return Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() }));
        }
    }
    socket.bind(SocketAddr::from((ip, rule.host_port)))?;
    socket.listen(128)
}

pub(super) fn bind_reason(error: &io::Error) -> &'static str {
    match error.kind() {
        io::ErrorKind::AddrInUse => "port_in_use",
        io::ErrorKind::AddrNotAvailable => "address_unavailable",
        _ => "bind_failed",
    }
}

pub(super) async fn run(
    rule: PortForwardRecord,
    handle: InstanceHandle,
    status: SharedStatus,
    cancel: CancellationToken,
    capacity: Arc<Semaphore>,
) {
    let mut changes = handle.watch_status();
    loop {
        if cancel.is_cancelled() {
            return;
        }
        if !rule.enabled {
            set_status(&status, PortForwardState::Disabled, None);
            cancel.cancelled().await;
            return;
        }
        if !matches!(changes.borrow().state, InstanceState::Running) {
            set_status(&status, PortForwardState::Stopped, None);
        } else {
            let available = rule.bind_address == "127.0.0.1"
                || super::interfaces()
                    .await
                    .is_ok_and(|addresses| interfaces::allowed(&rule.bind_address, &addresses));
            if !available {
                set_status(
                    &status,
                    PortForwardState::Error,
                    Some("address_unavailable"),
                );
            } else {
                match bind(&rule) {
                    Ok(listener) => {
                        set_status(&status, PortForwardState::Listening, None);
                        serve(
                            listener,
                            &rule,
                            &handle,
                            &mut changes,
                            &status,
                            &cancel,
                            &capacity,
                        )
                        .await;
                    }
                    Err(error) => {
                        set_status(&status, PortForwardState::Error, Some(bind_reason(&error)))
                    }
                }
            }
        }
        tokio::select! {
            biased;
            () = cancel.cancelled() => return,
            result = changes.changed() => if result.is_err() { return; },
            () = tokio::time::sleep(Duration::from_secs(1)) => {},
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn serve(
    listener: TcpListener,
    rule: &PortForwardRecord,
    handle: &InstanceHandle,
    changes: &mut tokio::sync::watch::Receiver<cm_proto::InstanceStatus>,
    status: &SharedStatus,
    cancel: &CancellationToken,
    capacity: &Arc<Semaphore>,
) {
    let generation = cancel.child_token();
    let mut connections = JoinSet::new();
    let mut interfaces_tick = tokio::time::interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            biased;
            () = cancel.cancelled() => break,
            result = changes.changed() => {
                if result.is_err() || !matches!(changes.borrow().state, InstanceState::Running) { break; }
            }
            _ = interfaces_tick.tick(), if rule.bind_address != "127.0.0.1" => {
                if !super::interfaces().await.is_ok_and(|entries| interfaces::allowed(&rule.bind_address, &entries)) {
                    set_status(status, PortForwardState::Error, Some("address_unavailable"));
                    break;
                }
            }
            Some(_) = connections.join_next(), if !connections.is_empty() => {},
            accepted = listener.accept() => {
                let Ok((stream, _)) = accepted else {
                    set_status(status, PortForwardState::Error, Some("bind_failed"));
                    break;
                };
                if connections.len() >= 64 { drop(stream); continue; }
                let Ok(permit) = Arc::clone(capacity).try_acquire_owned() else { drop(stream); continue; };
                let handle = handle.clone();
                let cancel = generation.clone();
                let port = rule.guest_port;
                let status = Arc::clone(status);
                connections.spawn(async move {
                    let _permit = permit;
                    let result = forward(stream, handle, port, &cancel).await;
                    if !cancel.is_cancelled() {
                        if result.is_err() {
                            set_status(&status, PortForwardState::Listening, Some("service_unavailable"));
                        } else { set_status(&status, PortForwardState::Listening, None); }
                    }
                });
            }
        }
    }
    drop(listener);
    generation.cancel();
    if tokio::time::timeout(Duration::from_millis(200), async {
        while connections.join_next().await.is_some() {}
    })
    .await
    .is_err()
    {
        connections.abort_all();
        while connections.join_next().await.is_some() {}
    }
}

async fn forward(
    mut incoming: TcpStream,
    handle: InstanceHandle,
    port: u16,
    cancel: &CancellationToken,
) -> io::Result<()> {
    let outcome = {
        let transfer = forward_channel(&mut incoming, &handle, port);
        tokio::pin!(transfer);
        tokio::select! {
            biased;
            () = cancel.cancelled() => None,
            result = &mut transfer => Some(result),
        }
    };
    if outcome.as_ref().is_none_or(|result| result.is_err()) {
        // Interrupted transfers release the old connections before the exclusive listener rebinds.
        reset_interrupted(&incoming);
    }
    outcome.unwrap_or(Ok(()))
}

#[cfg(unix)]
#[allow(unsafe_code)]
fn reset_interrupted(stream: &TcpStream) {
    use std::os::fd::AsRawFd;
    let option = libc::linger {
        l_onoff: 1,
        l_linger: 0,
    };
    // SAFETY: the live socket and native linger value have the documented layout and size.
    unsafe {
        libc::setsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_LINGER,
            (&option as *const libc::linger).cast(),
            std::mem::size_of::<libc::linger>() as libc::socklen_t,
        );
    }
}

#[cfg(not(any(unix, windows)))]
fn reset_interrupted(_stream: &TcpStream) {}

#[cfg(windows)]
#[allow(unsafe_code)]
fn reset_interrupted(stream: &TcpStream) {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{LINGER, SO_LINGER, SOL_SOCKET, setsockopt};
    // Zero linger sends RST without waiting on this thread; positive linger is never used.
    let option = LINGER {
        l_onoff: 1,
        l_linger: 0,
    };
    // SAFETY: the stream is live and the option has the documented native LINGER layout.
    unsafe {
        setsockopt(
            stream.as_raw_socket() as _,
            SOL_SOCKET,
            SO_LINGER,
            (&option as *const LINGER).cast(),
            std::mem::size_of::<LINGER>() as i32,
        );
    }
}

async fn forward_channel(
    incoming: &mut TcpStream,
    handle: &InstanceHandle,
    port: u16,
) -> io::Result<()> {
    if !matches!(handle.status().state, InstanceState::Running) {
        return Err(io::Error::other("Linux is stopped"));
    }
    let account = handle
        .account()
        .ok_or_else(|| io::Error::other("Linux is unavailable"))?;
    let _activity = handle
        .hold()
        .await
        .map_err(|_| io::Error::other("Linux is stopped"))?;
    let mut guest = tokio::time::timeout(Duration::from_secs(5), account.open_tcp(port))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "Linux service timed out"))?
        .map_err(|_| io::Error::other("Linux service is unavailable"))?;
    relay(incoming, &mut guest).await
}

async fn relay<A, B>(incoming: &mut A, guest: &mut B) -> io::Result<()>
where
    A: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    B: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    tokio::io::copy_bidirectional(incoming, guest)
        .await
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn relay_preserves_half_close_and_response_after_request_eof() {
        let (mut client, mut inbound) = tokio::io::duplex(128);
        let (mut outbound, mut service) = tokio::io::duplex(128);
        let task = tokio::spawn(async move {
            relay(&mut inbound, &mut outbound).await.unwrap();
        });
        client.write_all(b"request").await.unwrap();
        client.shutdown().await.unwrap();
        let mut request = Vec::new();
        service.read_to_end(&mut request).await.unwrap();
        assert_eq!(request, b"request");
        service.write_all(b"response after EOF").await.unwrap();
        service.shutdown().await.unwrap();
        let mut response = Vec::new();
        client.read_to_end(&mut response).await.unwrap();
        assert_eq!(response, b"response after EOF");
        task.await.unwrap();
    }

    #[tokio::test]
    async fn fully_closed_connections_do_not_prevent_exclusive_rebind() {
        let rule = PortForwardRecord {
            id: "test".into(),
            instance: cm_model::InstanceId::generate(),
            bind_address: "127.0.0.1".into(),
            host_port: 0,
            guest_port: 3000,
            enabled: true,
        };
        let listener = bind(&rule).unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut client = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let (mut accepted, _) = listener.accept().await.unwrap();
        accepted.write_all(b"complete response").await.unwrap();
        accepted.shutdown().await.unwrap();
        let mut response = Vec::new();
        client.read_to_end(&mut response).await.unwrap();
        client.shutdown().await.unwrap();
        let mut request = Vec::new();
        accepted.read_to_end(&mut request).await.unwrap();
        drop(accepted);
        drop(listener);
        assert_eq!(response, b"complete response");
        assert!(
            bind(&PortForwardRecord {
                host_port: port,
                ..rule
            })
            .is_ok()
        );
    }

    #[tokio::test]
    async fn exact_bind_reports_conflicts_and_does_not_reserve_after_drop() {
        let rule = PortForwardRecord {
            id: "test".into(),
            instance: cm_model::InstanceId::generate(),
            bind_address: "127.0.0.1".into(),
            host_port: 0,
            guest_port: 3000,
            enabled: true,
        };
        let listener = bind(&rule).unwrap();
        let port = listener.local_addr().unwrap().port();
        let occupied = PortForwardRecord {
            host_port: port,
            ..rule
        };
        assert_eq!(bind_reason(&bind(&occupied).unwrap_err()), "port_in_use");
        drop(listener);
        assert!(bind(&occupied).is_ok());
        let wildcard = TcpSocket::new_v4().unwrap();
        wildcard.set_reuseaddr(true).unwrap();
        wildcard.bind("0.0.0.0:0".parse().unwrap()).unwrap();
        let wildcard = wildcard.listen(16).unwrap();
        let exact = PortForwardRecord {
            host_port: wildcard.local_addr().unwrap().port(),
            ..occupied
        };
        assert_eq!(bind_reason(&bind(&exact).unwrap_err()), "port_in_use");
        let mut original_client = TcpStream::connect(("127.0.0.1", exact.host_port))
            .await
            .unwrap();
        let (mut original_service, _) = wildcard.accept().await.unwrap();
        original_service
            .write_all(b"original service")
            .await
            .unwrap();
        let mut response = [0; 16];
        original_client.read_exact(&mut response).await.unwrap();
        assert_eq!(&response, b"original service");
    }
}
