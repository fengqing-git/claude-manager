//! Owned QEMU child lifecycle; Windows Job containment comes from cm-platform.

use std::time::Duration;

use tokio::io::BufReader;
use tokio::sync::mpsc;

use super::lifecycle::{Process, Request};
use super::{Endpoints, QemuFiles, Qmp};
use crate::{GuestStream, NicTransport, VmError, VmEvent, VmSpec};

pub(super) async fn launch(
    spec: &VmSpec,
    files: &QemuFiles,
    holds: Vec<std::fs::File>,
) -> Result<Process, VmError> {
    let ethernet = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(VmError::io("binding private Ethernet channel"))?;
    let management = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(VmError::io("binding private management channel"))?;
    let endpoints = Endpoints {
        ethernet: v4(ethernet
            .local_addr()
            .map_err(VmError::io("reading Ethernet endpoint"))?)?,
        management: v4(management
            .local_addr()
            .map_err(VmError::io("reading management endpoint"))?)?,
    };
    super::arguments(spec, files, endpoints)?;
    let broker = super::broker::Broker::start(spec, files, endpoints).await?;
    let identity = cm_platform::ProcessIdentity::of(broker.pid)
        .map_err(VmError::io("recording isolated QEMU identity"))?
        .ok_or(VmError::ChannelClosed)?;
    let (io, lease) = broker.split();
    let (reader, writer) = tokio::io::split(io);
    let established = async {
        let mut qmp = Qmp::negotiate(BufReader::new(reader), writer)
            .await
            .map_err(|error| lease.startup_failure(error))?;
        let status = qmp.execute("query-status").await?;
        if status.get("running").and_then(serde_json::Value::as_bool) != Some(false) {
            return Err(VmError::Protocol(
                "QEMU must remain paused before NIC attachment".into(),
            ));
        }
        let ethernet = accept_child(&ethernet, &identity).await?;
        let management = accept_child(&management, &identity).await?;
        Ok::<_, VmError>((qmp, ethernet, management))
    }
    .await;
    let (qmp, ethernet, management) = match established {
        Ok(value) => value,
        Err(error) => {
            stop(&lease, &identity).await?;
            return Err(error);
        }
    };
    let (control, receive, finished) = super::lifecycle::channel();
    let (events, output) = mpsc::channel(8);
    tokio::spawn(async move {
        super::lifecycle::run_held(run(lease, identity, qmp, receive, events), holds, finished)
            .await;
    });
    Ok(Process {
        control,
        ethernet: NicTransport::Stream(GuestStream::new(ethernet)),
        management: GuestStream::new(management),
        events: output,
    })
}
async fn accept_child(
    listener: &tokio::net::TcpListener,
    identity: &cm_platform::ProcessIdentity,
) -> Result<tokio::net::TcpStream, VmError> {
    let timeout = Duration::from_secs(10);
    tokio::time::timeout(timeout, async {
        for _ in 0..16 {
            let (stream, _) = listener
                .accept()
                .await
                .map_err(VmError::io("accepting QEMU channel"))?;
            if super::windows::peer_is_child(&stream, identity.pid)
                .map_err(VmError::io("attributing QEMU channel"))?
            {
                let current = cm_platform::ProcessIdentity::of(identity.pid)
                    .map_err(VmError::io("rechecking QEMU process identity"))?
                    .ok_or(VmError::ChannelClosed)?;
                if !identity.is_same_process(&current) {
                    return Err(VmError::ChannelClosed);
                }
                stream
                    .set_nodelay(true)
                    .map_err(VmError::io("configuring QEMU channel"))?;
                return Ok(stream);
            }
        }
        Err(VmError::Protocol(
            "private QEMU channel rejected unrelated processes".into(),
        ))
    })
    .await
    .map_err(|_| VmError::Timeout {
        operation: "QEMU channel connection",
        timeout,
    })?
}

fn v4(address: std::net::SocketAddr) -> Result<std::net::SocketAddrV4, VmError> {
    match address {
        std::net::SocketAddr::V4(value) => Ok(value),
        _ => Err(VmError::Protocol("expected IPv4 loopback endpoint".into())),
    }
}

type ManagedQmp = Qmp<
    BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>,
    tokio::io::WriteHalf<tokio::io::DuplexStream>,
>;
async fn run(
    mut lease: super::broker::Lease,
    identity: cm_platform::ProcessIdentity,
    mut qmp: ManagedQmp,
    mut requests: mpsc::Receiver<Request>,
    events: mpsc::Sender<VmEvent>,
) {
    let mut running = false;
    let mut blockstats = super::blockstats::Blockstats::default();
    loop {
        tokio::select! {
            _=lease.exit.changed()=>{let code=*lease.exit.borrow();let event=match code{Some(Some(0))=>VmEvent::GuestStopped,Some(Some(code))=>VmEvent::Crashed(format!("isolated QEMU exited {code}")),_=>VmEvent::Crashed("privileged QEMU control channel closed".into())};let _=events.try_send(event);break;},
            request=requests.recv()=>match request{
                Some(Request::Start(reply))=>{if running{let _=reply.send(Ok(()));continue;}let result=qmp.execute("cont").await.map(drop);if result.is_ok(){running=true;let _=events.try_send(VmEvent::Running);}let _=reply.send(result);},
                Some(Request::Stop(reply))=>{let _=reply.send(qmp.execute("system_powerdown").await.map(drop));},
                Some(Request::Usage(reply))=>{let disk=blockstats.read(&mut qmp).await;let _=reply.send(Ok(crate::VmUsage{processes:vec![identity.clone()],disk}));},
                Some(Request::Force(reply))=>{capture_before_stop(&mut qmp).await;let result=stop(&lease,&identity).await;let event=if result.is_ok(){VmEvent::GuestStopped}else{VmEvent::Crashed("isolated QEMU shutdown was not confirmed".into())};let _=reply.send(result);let _=events.try_send(event);break;},
                None=>{let _=stop(&lease,&identity).await;break;},
            }
        }
    }
}
async fn capture_before_stop(qmp: &mut ManagedQmp) {
    if !super::boot_diagnostics::enabled(
        cm_platform::env_override(cm_platform::EnvOverride::WindowsBootDiagnostics).as_deref(),
    ) {
        return;
    }
    let consoles = [
        super::boot_diagnostics::Console::Uart,
        super::boot_diagnostics::Console::Virtio,
    ];
    let mut captured = [Vec::new(), Vec::new()];
    let mut failed = [false; 2];
    let capture = async {
        for (index, console) in consoles.into_iter().enumerate() {
            for _ in 0..4 {
                match qmp.read_boot_console(console).await {
                    Ok(bytes) if bytes.is_empty() => break,
                    Ok(bytes) => captured[index].extend(bytes),
                    Err(_) => {
                        failed[index] = true;
                        break;
                    }
                }
            }
        }
    };
    if tokio::time::timeout(Duration::from_secs(2), capture)
        .await
        .is_err()
    {
        tracing::warn!(
            stage = "windows_boot_console_timeout",
            "Opt-in console deadline expired"
        );
    }
    for (index, console) in consoles.into_iter().enumerate() {
        let preview = super::boot_diagnostics::preview(&captured[index]);
        tracing::warn!(
            stage = "windows_boot_console",
            console = console.name(),
            captured_bytes = captured[index].len(),
            read_failed = failed[index],
            preview = %preview,
            "Opt-in Windows boot console diagnostics"
        );
    }
}

async fn stop(
    lease: &super::broker::Lease,
    identity: &cm_platform::ProcessIdentity,
) -> Result<(), VmError> {
    let _ = lease.stop().await;
    let timeout = Duration::from_secs(10);
    tokio::time::timeout(timeout, async {
        loop {
            let current = cm_platform::ProcessIdentity::of(identity.pid)
                .map_err(VmError::io("waiting for isolated QEMU shutdown"))?;
            if current
                .as_ref()
                .is_none_or(|current| !identity.is_same_process(current))
            {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .map_err(|_| VmError::Timeout {
        operation: "isolated QEMU shutdown",
        timeout,
    })?
}
