use super::*;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::qemu::GuestServices;
use crate::{FileShareProvider, GuestChannel, GuestShareLayout, MacAddress, NicSpec, ShareSet};
use tokio::sync::{Notify, Semaphore};

#[derive(Clone)]
struct StopGate {
    entered: Arc<Notify>,
    release: Arc<Semaphore>,
    stopped: Arc<AtomicBool>,
}

impl StopGate {
    fn new() -> Self {
        Self {
            entered: Arc::new(Notify::new()),
            release: Arc::new(Semaphore::new(0)),
            stopped: Arc::new(AtomicBool::new(false)),
        }
    }
}

#[async_trait]
impl VmControl for StopGate {
    async fn start(&self) -> Result<(), VmError> {
        Ok(())
    }

    async fn request_stop(&self) -> Result<(), VmError> {
        Ok(())
    }

    async fn force_stop(&self) -> Result<(), VmError> {
        self.entered.notify_one();
        let _permit = self.release.acquire().await.unwrap();
        self.stopped.store(true, Ordering::SeqCst);
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Failure {
    Attach,
    Shares,
}

struct Bridge(Failure);

#[async_trait]
impl ManagementBridge for Bridge {
    fn seed(&self) -> Result<crate::seed::GuestBridge, VmError> {
        Err(VmError::Unsupported("unused test seed"))
    }

    async fn prepare(&self, _spec: &VmSpec) -> Result<(), VmError> {
        Ok(())
    }

    async fn attach(
        &self,
        _spec: &VmSpec,
        _channel: GuestStream,
    ) -> Result<GuestServices, VmError> {
        match self.0 {
            Failure::Attach => Err(VmError::Protocol("attach fixture".into())),
            Failure::Shares => Ok(GuestServices {
                guest: Arc::new(ClosedGuest),
                shares: Arc::new(RejectedShares),
            }),
        }
    }
}

struct ClosedGuest;

#[async_trait]
impl GuestChannel for ClosedGuest {
    async fn connect(&self, _port: u32) -> Result<GuestStream, VmError> {
        Err(VmError::ChannelClosed)
    }
}

struct RejectedShares;

#[async_trait]
impl FileShareProvider for RejectedShares {
    fn guest_mounts(&self) -> GuestShareLayout {
        GuestShareLayout {
            fs_type: "fixture".into(),
            source: "fixture".into(),
            root: "/fixture".into(),
        }
    }

    async fn apply(&self, _shares: &ShareSet) -> Result<(), VmError> {
        Err(VmError::Protocol("shares fixture".into()))
    }
}

fn spec() -> VmSpec {
    VmSpec {
        id: uuid::Uuid::new_v4().to_string(),
        cpus: 2,
        memory_mib: 2048,
        root_disk: PathBuf::from("disk.img"),
        seed_disk: PathBuf::from("seed.img"),
        state_dir: PathBuf::from("vm"),
        hardware: None,
        guest_owner: crate::GuestOwner {
            uid: 1000,
            gid: 1000,
        },
        shares: ShareSet::default(),
        nics: vec![NicSpec {
            mac: MacAddress::for_instance("cleanup-fixture"),
            mtu: NicSpec::DEFAULT_MTU,
        }],
        hidden: Vec::new(),
        seed_identity: None,
    }
}

async fn failed_launch_waits_for_stop(failure: Failure, expected: &str) {
    let gate = StopGate::new();
    let (ethernet, _ethernet_peer) = tokio::io::duplex(64);
    let (management, _management_peer) = tokio::io::duplex(64);
    let (_, events) = mpsc::channel(1);
    let process = Process {
        control: Box::new(gate.clone()),
        ethernet: NicTransport::Stream(GuestStream::new(ethernet)),
        management: GuestStream::new(management),
        events,
    };
    let task = tokio::spawn(async move { finish_launch(&Bridge(failure), &spec(), process).await });
    tokio::time::timeout(Duration::from_secs(1), gate.entered.notified())
        .await
        .unwrap();
    assert!(!task.is_finished());
    assert!(!gate.stopped.load(Ordering::SeqCst));
    gate.release.add_permits(1);
    let result = tokio::time::timeout(Duration::from_secs(1), task)
        .await
        .unwrap()
        .unwrap();
    assert!(gate.stopped.load(Ordering::SeqCst));
    assert!(matches!(result, Err(VmError::Protocol(message)) if message == expected));
}

#[tokio::test]
async fn attach_failure_waits_for_the_owned_child_to_stop() {
    failed_launch_waits_for_stop(Failure::Attach, "attach fixture").await;
}

#[tokio::test]
async fn share_failure_waits_for_the_owned_child_to_stop() {
    failed_launch_waits_for_stop(Failure::Shares, "shares fixture").await;
}

async fn stop_waits_for_runner_and_holds(failed: bool) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("uefi-vars.fd");
    std::fs::write(&path, b"retained variables").unwrap();
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(3);
    }
    let holds = vec![options.open(&path).unwrap()];
    let (control, mut requests, finished) = channel();
    let (acknowledged, ack) = oneshot::channel();
    let (release, released) = oneshot::channel();
    tokio::spawn(run_held(
        async move {
            while let Some(request) = requests.recv().await {
                match request {
                    Request::Start(reply) | Request::Stop(reply) => {
                        reply.send(Ok(())).unwrap();
                    }
                    Request::Usage(reply) => {
                        reply.send(Err(VmError::Unsupported("usage"))).unwrap();
                    }
                    Request::Force(reply) => {
                        reply
                            .send(if failed {
                                Err(VmError::Protocol("stop fixture".into()))
                            } else {
                                Ok(())
                            })
                            .unwrap();
                        acknowledged.send(()).unwrap();
                        released.await.unwrap();
                        return;
                    }
                }
            }
            panic!("a force request must reach the runner");
        },
        holds,
        finished,
    ));
    control.start().await.unwrap();
    control.request_stop().await.unwrap();
    let mut stopped = tokio::spawn(async move { control.force_stop().await });
    tokio::time::timeout(Duration::from_secs(1), ack)
        .await
        .unwrap()
        .unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(20), &mut stopped)
            .await
            .is_err(),
        "a stop ACK must not release its caller"
    );
    #[cfg(windows)]
    assert!(std::fs::remove_file(&path).is_err());
    release.send(()).unwrap();
    let result = tokio::time::timeout(Duration::from_secs(1), stopped)
        .await
        .unwrap()
        .unwrap();
    if failed {
        assert!(matches!(result, Err(VmError::Protocol(message)) if message == "stop fixture"));
    } else {
        result.unwrap();
    }
    std::fs::remove_file(path).unwrap();
}

#[tokio::test]
async fn successful_force_stop_waits_for_runner_exit_and_releases_pinned_variables() {
    stop_waits_for_runner_and_holds(false).await;
}

#[tokio::test]
async fn failed_force_stop_also_waits_for_runner_cleanup() {
    stop_waits_for_runner_and_holds(true).await;
}

#[tokio::test]
async fn a_closed_request_channel_still_waits_for_runner_completion() {
    let (control, requests, finished) = channel();
    drop(requests);
    let mut stopped = tokio::spawn(async move { control.force_stop().await });
    assert!(
        tokio::time::timeout(Duration::from_millis(20), &mut stopped)
            .await
            .is_err()
    );
    run_held(async {}, Vec::new(), finished).await;
    tokio::time::timeout(Duration::from_secs(1), stopped)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn a_missing_completion_signal_does_not_report_a_successful_stop() {
    let (control, requests, finished) = channel();
    drop(requests);
    drop(finished);
    assert!(matches!(
        control.force_stop().await,
        Err(VmError::ChannelClosed)
    ));
}

#[tokio::test]
async fn usage_asks_the_runner_and_fails_once_it_is_gone() {
    let (control, mut requests, finished) = channel();
    let runner = tokio::spawn(async move {
        let Some(Request::Usage(reply)) = requests.recv().await else {
            panic!("expected a usage request");
        };
        let usage = crate::VmUsage {
            processes: Vec::new(),
            disk: Some(crate::DiskCounters {
                read_bytes: 1,
                written_bytes: 2,
            }),
        };
        reply.send(Ok(usage)).unwrap();
        finished.send_replace(true);
    });
    let usage = control.usage().await.unwrap();
    assert_eq!(usage.disk.map(|disk| disk.written_bytes), Some(2));
    runner.await.unwrap();
    assert!(matches!(control.usage().await, Err(VmError::ChannelClosed)));
}
