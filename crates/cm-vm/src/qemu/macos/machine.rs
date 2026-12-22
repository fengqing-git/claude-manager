//! The daemon-side handles of one helper-backed VM.

use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use cm_vmhelper::protocol::{ConfigureRequest, DaemonMessage, PROTOCOL_VERSION};
use tokio::io::{BufReader, ReadHalf, WriteHalf};
use tokio::net::UnixStream;
use tokio::process::Child;
use tokio::sync::mpsc;

use super::channel::{Closed, ControlChannel, Reply};
use super::config::{SHARE_ROOT, SHARE_TAG};
use super::folder_looks::FolderLooks;
use super::process;
use super::processes::VmProcesses;
use super::share_config;
use crate::error::VmError;
use crate::hypervisor::{FileShareProvider, GuestShareLayout, GuestStream, LaunchedVm};
use crate::qemu::blockstats::Blockstats;
use crate::qemu::lifecycle::{self, Request};
use crate::qemu::{Qmp, bridge};
use crate::spec::{ShareSet, VmSpec};
use crate::{NicTransport, VmEvent, VmUsage};

const EVENT_CAPACITY: usize = 32;
const STARTUP_REPORT_TIMEOUT: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy)]
pub(crate) struct Timeouts {
    pub hello: Duration,
    pub configure: Duration,
    pub operation: Duration,
    pub stop: Duration,
    pub exit: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            hello: Duration::from_secs(5),
            // Includes opening the shared folders, which may be on a slow volume.
            configure: Duration::from_secs(20),
            operation: Duration::from_secs(10),
            // The helper's own shutdown deadline is 5 s.
            stop: Duration::from_secs(7),
            exit: Duration::from_secs(7),
        }
    }
}

/// Greets a freshly spawned helper and has it start QEMU paused.
pub(crate) async fn establish(
    stream: UnixStream,
    helper: Option<(Child, PathBuf)>,
    request: ConfigureRequest,
    spec: &VmSpec,
    looks: FolderLooks,
    timeouts: Timeouts,
) -> Result<LaunchedVm, VmError> {
    let lock_path = request.lock_path.clone();
    let qemu_path = request.qemu.clone();
    let (child, helper_path) = helper.unzip();
    let (helper_events, mut helper_events_receiver) = mpsc::channel(EVENT_CAPACITY);
    let (channel, greeting) = ControlChannel::spawn(stream, helper_events);
    let greeting = match tokio::time::timeout(timeouts.hello, greeting).await {
        Ok(Ok(greeting)) => greeting,
        Ok(Err(_)) => return Err(closed_error(&channel)),
        Err(_) => {
            return Err(VmError::Timeout {
                operation: "hello",
                timeout: timeouts.hello,
            });
        }
    };
    if greeting.protocol != PROTOCOL_VERSION {
        return Err(VmError::ProtocolMismatch {
            expected: PROTOCOL_VERSION,
            found: greeting.protocol,
        });
    }
    tracing::info!(
        pid = greeting.pid,
        helper_version = %greeting.helper_version,
        instance = %request.instance_id,
        "VM helper ready"
    );

    let reply = channel
        .configure(
            timeouts.configure,
            DaemonMessage::Configure(Box::new(request)),
        )
        .await?;
    let [ethernet, management, qmp] = match reply {
        Reply::Configured(descriptors) => descriptors,
        Reply::ConfigError(message) => return Err(VmError::ConfigRejected(message)),
        other => return Err(unexpected("configure", &other)),
    };

    let (control, requests, finished) = lifecycle::channel();
    let (events, events_receiver) = mpsc::channel(EVENT_CAPACITY);
    let established = async {
        let (reader, writer) = tokio::io::split(adopt(qmp)?);
        let mut qmp = Qmp::negotiate(BufReader::new(reader), writer).await?;
        let status = qmp.execute("query-status").await?;
        if status.get("running").and_then(serde_json::Value::as_bool) != Some(false) {
            return Err(VmError::Protocol(
                "QEMU must remain paused before NIC attachment".into(),
            ));
        }
        let guest = bridge::ssh_channel(spec, GuestStream::new(adopt(management)?))?;
        let ethernet = NicTransport::Stream(GuestStream::new(adopt(ethernet)?));
        Ok::<_, VmError>((qmp, guest, ethernet))
    }
    .await;
    let (qmp, guest, ethernet) = match established {
        Ok(parts) => parts,
        // Returning drops the channel: the closed socket makes the helper stop QEMU.
        Err(error) => return Err(startup_failure(error, &mut helper_events_receiver).await),
    };
    let helper_pid = child.as_ref().and_then(Child::id).unwrap_or(greeting.pid);
    let runner = run(Run {
        channel: Arc::clone(&channel),
        child,
        qmp,
        processes: VmProcesses::new(helper_pid),
        blockstats: Blockstats::default(),
        requests,
        helper_events: helper_events_receiver,
        events,
        timeouts,
        orphan_check: helper_path.map(|helper| OrphanCheck {
            helper,
            lock: lock_path,
            qemu: qemu_path,
        }),
    });
    tokio::spawn(lifecycle::run_held(runner, Vec::new(), finished));
    Ok(LaunchedVm {
        control,
        nic_fds: vec![ethernet],
        guest,
        shares: Arc::new(HelperShares {
            channel,
            timeouts,
            looks,
            exposed: tokio::sync::Mutex::new(spec.shares.clone()),
        }),
        events: events_receiver,
    })
}

/// A QEMU that refused to start closes QMP first; the helper then reports QEMU's own words.
async fn startup_failure(error: VmError, helper_events: &mut mpsc::Receiver<VmEvent>) -> VmError {
    let reported = tokio::time::timeout(STARTUP_REPORT_TIMEOUT, helper_events.recv()).await;
    match reported {
        Ok(Some(VmEvent::Crashed(message))) => VmError::StartFailed(message),
        _ => error,
    }
}

fn adopt(descriptor: OwnedFd) -> Result<UnixStream, VmError> {
    let stream = std::os::unix::net::UnixStream::from(descriptor);
    stream
        .set_nonblocking(true)
        .map_err(VmError::io("configuring a QEMU channel"))?;
    UnixStream::from_std(stream).map_err(VmError::io("registering a QEMU channel"))
}

type ManagedQmp = Qmp<BufReader<ReadHalf<UnixStream>>, WriteHalf<UnixStream>>;

struct Run {
    channel: Arc<ControlChannel>,
    child: Option<Child>,
    qmp: ManagedQmp,
    processes: VmProcesses,
    blockstats: Blockstats,
    requests: mpsc::Receiver<Request>,
    helper_events: mpsc::Receiver<VmEvent>,
    events: mpsc::Sender<VmEvent>,
    timeouts: Timeouts,
    orphan_check: Option<OrphanCheck>,
}

struct OrphanCheck {
    helper: PathBuf,
    lock: String,
    qemu: String,
}

/// Ends when the VM is gone. Ending because the control handle was dropped releases the
/// channel, whose closed socket makes the helper stop QEMU.
async fn run(mut run: Run) {
    let mut is_running = false;
    loop {
        tokio::select! {
            event = run.helper_events.recv() => {
                let event = event.unwrap_or_else(|| VmEvent::Crashed("the VM helper exited".into()));
                reap(&mut run.child, run.timeouts).await;
                if let (VmEvent::Crashed(_), Some(check)) = (&event, &run.orphan_check) {
                    process::stop_orphan(&check.helper, &check.lock, &check.qemu).await;
                }
                let _ = run.events.try_send(event);
                return;
            }
            request = run.requests.recv() => match request {
                Some(Request::Start(reply)) => {
                    if is_running {
                        let _ = reply.send(Ok(()));
                        continue;
                    }
                    let result = run.qmp.execute("cont").await.map(drop);
                    if result.is_ok() {
                        is_running = true;
                        let _ = run.events.try_send(VmEvent::Running);
                    }
                    let _ = reply.send(result);
                }
                Some(Request::Stop(reply)) => {
                    let _ = reply.send(run.qmp.execute("system_powerdown").await.map(drop));
                }
                Some(Request::Force(reply)) => {
                    force_stop(&run.channel, &mut run.child, run.timeouts).await;
                    let _ = reply.send(Ok(()));
                    let _ = run.events.try_send(VmEvent::GuestStopped);
                    return;
                }
                Some(Request::Usage(reply)) => {
                    let usage = VmUsage {
                        processes: run.processes.current(),
                        disk: run.blockstats.read(&mut run.qmp).await,
                    };
                    let _ = reply.send(Ok(usage));
                }
                None => return,
            }
        }
    }
}

async fn force_stop(channel: &ControlChannel, child: &mut Option<Child>, timeouts: Timeouts) {
    let result = channel
        .call("force_stop", timeouts.stop, |req| {
            DaemonMessage::ForceStop { req }
        })
        .await;
    match result {
        Ok(Reply::Done) | Err(VmError::ChannelClosed) => {}
        Ok(Reply::Failed(message)) => {
            tracing::warn!(%message, "helper could not stop the VM cleanly");
        }
        Ok(other) => tracing::warn!(?other, "unexpected reply to force_stop"),
        Err(error) => tracing::warn!(%error, "force_stop got no answer"),
    }
    // Whatever the helper said, the VM is gone once the helper is.
    reap(child, timeouts).await;
}

async fn reap(child: &mut Option<Child>, timeouts: Timeouts) {
    let Some(child) = child.as_mut() else {
        return;
    };
    match tokio::time::timeout(timeouts.exit, child.wait()).await {
        Ok(Ok(status)) => tracing::debug!(%status, "VM helper exited"),
        Ok(Err(error)) => tracing::warn!(%error, "cannot wait for the VM helper"),
        Err(_) => {
            // The last resort: the helper can no longer stop QEMU, but the next start of this
            // account finds the orphan through the VM lock and stops it first.
            tracing::warn!("VM helper did not exit; killing it");
            if let Err(error) = child.kill().await {
                tracing::warn!(%error, "cannot kill the VM helper");
            }
        }
    }
}

struct HelperShares {
    channel: Arc<ControlChannel>,
    timeouts: Timeouts,
    looks: FolderLooks,
    /// What the helper is certain to expose. Locked for a whole update, because the next one
    /// starts from what it leaves.
    exposed: tokio::sync::Mutex<ShareSet>,
}

#[async_trait]
impl FileShareProvider for HelperShares {
    fn guest_mounts(&self) -> GuestShareLayout {
        GuestShareLayout {
            fs_type: "virtiofs".into(),
            source: SHARE_TAG.into(),
            root: SHARE_ROOT.into(),
        }
    }

    async fn apply(&self, shares: &ShareSet) -> Result<(), VmError> {
        let mut exposed = self.exposed.lock().await;
        let configs = share_config::share_configs(shares, &exposed, &self.looks).await?;
        // The helper withdraws first and may then fail, or never answer. Until it says that it is
        // done, only what stays exposed either way is certain.
        share_config::retain_kept(&mut exposed, shares);
        match self
            .channel
            .call("set_shares", self.timeouts.operation, |req| {
                DaemonMessage::SetShares {
                    req,
                    shares: configs,
                }
            })
            .await?
        {
            Reply::Done => {
                exposed.clone_from(shares);
                Ok(())
            }
            Reply::Failed(message) => Err(VmError::OperationFailed {
                operation: "set_shares",
                message,
            }),
            other => Err(unexpected("set_shares", &other)),
        }
    }
}

fn closed_error(channel: &ControlChannel) -> VmError {
    match channel.close_reason() {
        Some(Closed::Broken(reason)) => VmError::Protocol(reason),
        _ => VmError::ChannelClosed,
    }
}

fn unexpected(operation: &'static str, reply: &Reply) -> VmError {
    VmError::Protocol(format!("unexpected reply to {operation}: {reply:?}"))
}
