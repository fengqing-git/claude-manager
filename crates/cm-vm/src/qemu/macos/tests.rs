//! The control channel and VM handles against an in-process fake helper and a fake QMP peer.
//!
//! The fake speaks raw JSON on a blocking socket (not the protocol types), so the two sides
//! check each other.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, IoSlice, Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream as StdStream;
use std::time::Duration;

use cm_vmhelper::protocol::{ConfigureRequest, PROTOCOL_VERSION};
use nix::sys::socket::{ControlMessage, MsgFlags, sendmsg};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::folder_looks::FolderLooks;
use super::folder_looks::tests::FakeDisk;
use super::machine::{self, Timeouts};
use super::{MacAssets, QemuHypervisor};
use crate::error::VmError;
use crate::hypervisor::{Hypervisor, LaunchedVm, VmEvent};
use crate::spec::{
    ConversationView, GuestOwner, MacAddress, NicSpec, ShareKey, ShareSet, SharedDir, VmSpec,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Quirk {
    None,
    WrongProtocol,
    RejectConfigure,
    DieAfterConfigure,
    MissingDescriptors,
    HugeFrame,
    QmpRunning,
    RefuseShares,
}

#[derive(Debug, PartialEq, Eq)]
enum Seen {
    Shares(Value),
    ForceStop,
    /// The daemon closed its end of the control socket.
    InputClosed,
    Qmp(String),
}

struct FakeHelper {
    socket: StdStream,
    quirk: Quirk,
    seen: mpsc::UnboundedSender<Seen>,
    /// Never closed while it may still be in flight: XNU would disconnect it.
    sent: Vec<OwnedFd>,
}

impl FakeHelper {
    fn run(mut self) {
        let protocol = if self.quirk == Quirk::WrongProtocol {
            1
        } else {
            PROTOCOL_VERSION
        };
        self.send(
            json!({
                "type": "hello",
                "protocol": protocol,
                "helper_version": "test",
                "pid": std::process::id(),
            }),
            &[],
        );
        if self.quirk == Quirk::HugeFrame {
            let _ = self.socket.write_all(&u32::MAX.to_be_bytes());
            return;
        }
        while let Some(message) = self.receive() {
            match message["type"].as_str() {
                Some("configure") => {
                    if self.quirk == Quirk::RejectConfigure {
                        self.send(json!({"type": "config_error", "message": "no"}), &[]);
                        continue;
                    }
                    if self.quirk == Quirk::MissingDescriptors {
                        self.send(json!({"type": "configured"}), &[]);
                        continue;
                    }
                    let (ethernet, ethernet_peer) = StdStream::pair().unwrap();
                    let (management, management_peer) = StdStream::pair().unwrap();
                    let (qmp, qmp_peer) = StdStream::pair().unwrap();
                    let quirk = self.quirk;
                    let seen = self.seen.clone();
                    std::thread::spawn(move || fake_qmp(qmp_peer, quirk, &seen));
                    std::thread::spawn(move || keep_open(ethernet_peer));
                    std::thread::spawn(move || keep_open(management_peer));
                    self.send(
                        json!({"type": "configured"}),
                        &[ethernet.into(), management.into(), qmp.into()],
                    );
                    if self.quirk == Quirk::DieAfterConfigure {
                        return;
                    }
                }
                Some("set_shares") => {
                    let req = message["req"].clone();
                    let _ = self.seen.send(Seen::Shares(message["shares"].clone()));
                    let reply = if self.quirk == Quirk::RefuseShares {
                        json!({"type": "op_failed", "req": req, "message": "no"})
                    } else {
                        json!({"type": "shares_set", "req": req})
                    };
                    self.send(reply, &[]);
                }
                Some("force_stop") => {
                    let req = message["req"].clone();
                    let _ = self.seen.send(Seen::ForceStop);
                    self.send(json!({"type": "stopped", "req": req}), &[]);
                    return;
                }
                other => panic!("unexpected message {other:?}"),
            }
        }
        let _ = self.seen.send(Seen::InputClosed);
    }

    fn receive(&mut self) -> Option<Value> {
        let mut header = [0u8; 4];
        self.socket.read_exact(&mut header).ok()?;
        let mut payload = vec![0u8; u32::from_be_bytes(header) as usize];
        self.socket.read_exact(&mut payload).ok()?;
        Some(serde_json::from_slice(&payload).unwrap())
    }

    fn send(&mut self, message: Value, descriptors: &[OwnedFd]) {
        let body = serde_json::to_vec(&message).unwrap();
        let mut frame = (body.len() as u32).to_be_bytes().to_vec();
        frame.extend_from_slice(&body);
        if descriptors.is_empty() {
            self.socket.write_all(&frame).unwrap();
            return;
        }
        let raw: Vec<_> = descriptors.iter().map(AsRawFd::as_raw_fd).collect();
        sendmsg::<()>(
            self.socket.as_raw_fd(),
            &[IoSlice::new(&frame)],
            &[ControlMessage::ScmRights(&raw)],
            MsgFlags::empty(),
            None,
        )
        .unwrap();
        for descriptor in descriptors {
            self.sent.push(descriptor.try_clone().unwrap());
        }
    }
}

fn keep_open(stream: StdStream) {
    let _ = (&stream).read(&mut [0u8; 1]);
}

fn fake_qmp(stream: StdStream, quirk: Quirk, seen: &mpsc::UnboundedSender<Seen>) {
    let mut writer = stream.try_clone().unwrap();
    writeln!(writer, r#"{{"QMP":{{"version":{{}},"capabilities":[]}}}}"#).unwrap();
    for line in BufReader::new(stream).lines() {
        let Ok(line) = line else { return };
        let request: Value = serde_json::from_str(&line).unwrap();
        let command = request["execute"].as_str().unwrap().to_owned();
        let result = match command.as_str() {
            "query-status" => {
                json!({"running": quirk == Quirk::QmpRunning, "status": "prelaunch"})
            }
            "query-blockstats" => json!([
                {"device": "seed", "stats": {"rd_bytes": 7, "wr_bytes": 0}},
                {"device": "root", "stats": {"rd_bytes": 512, "wr_bytes": 1024}},
            ]),
            _ => json!({}),
        };
        let _ = seen.send(Seen::Qmp(command));
        let reply = json!({"return": result, "id": request["id"]});
        if writeln!(writer, "{reply}").is_err() {
            return;
        }
    }
}

fn spec() -> VmSpec {
    VmSpec {
        id: "7d939e43-15f4-4f7d-84a3-53f180ca9f15".into(),
        cpus: 2,
        memory_mib: 2048,
        root_disk: "/d".into(),
        seed_disk: "/s".into(),
        nics: vec![NicSpec {
            mac: MacAddress::for_instance("x"),
            mtu: NicSpec::DEFAULT_MTU,
        }],
        shares: ShareSet::default(),
        state_dir: "/v".into(),
        guest_owner: GuestOwner { uid: 501, gid: 20 },
        hardware: None,
        hidden: Vec::new(),
        seed_identity: None,
    }
}

fn request() -> ConfigureRequest {
    ConfigureRequest {
        protocol: PROTOCOL_VERSION,
        instance_id: "x".into(),
        cpus: 2,
        memory_mib: 2048,
        mac: "02:00:00:00:00:01".into(),
        qemu: "/q".into(),
        firmware: "/f".into(),
        root_disk: "/r".into(),
        seed_disk: "/s".into(),
        uefi_vars: "/v".into(),
        console_log: "/c".into(),
        lock_path: "/l".into(),
        owner_uid: 501,
        owner_gid: 20,
        shares: Vec::new(),
        smbios: Vec::new(),
        disk_serial: None,
        presentation: None,
        disk_identity: None,
        hidden: Vec::new(),
    }
}

fn fast() -> Timeouts {
    Timeouts {
        hello: Duration::from_secs(5),
        configure: Duration::from_secs(5),
        operation: Duration::from_secs(5),
        stop: Duration::from_secs(5),
        exit: Duration::from_secs(5),
    }
}

async fn launch(quirk: Quirk) -> (Result<LaunchedVm, VmError>, mpsc::UnboundedReceiver<Seen>) {
    launch_with(quirk, &spec(), FolderLooks::default()).await
}

async fn launch_with(
    quirk: Quirk,
    spec: &VmSpec,
    looks: FolderLooks,
) -> (Result<LaunchedVm, VmError>, mpsc::UnboundedReceiver<Seen>) {
    let (daemon, helper) = StdStream::pair().unwrap();
    let (seen, seen_receiver) = mpsc::unbounded_channel();
    std::thread::spawn(move || {
        FakeHelper {
            socket: helper,
            quirk,
            seen,
            sent: Vec::new(),
        }
        .run();
    });
    daemon.set_nonblocking(true).unwrap();
    let stream = tokio::net::UnixStream::from_std(daemon).unwrap();
    let launched = machine::establish(stream, None, request(), spec, looks, fast()).await;
    (launched, seen_receiver)
}

/// A VM launched with `shares`, and what its helper and QEMU see after that.
async fn launch_sharing(
    quirk: Quirk,
    shares: ShareSet,
    looks: FolderLooks,
) -> (LaunchedVm, mpsc::UnboundedReceiver<Seen>) {
    let spec = VmSpec { shares, ..spec() };
    let (launched, mut seen) = launch_with(quirk, &spec, looks).await;
    let vm = launched.unwrap();
    expect_qmp(&mut seen, "qmp_capabilities").await;
    expect_qmp(&mut seen, "query-status").await;
    (vm, seen)
}

/// Ordinary folders, by key and path.
fn folders(folders: &[(&str, &str)]) -> ShareSet {
    ShareSet(
        folders
            .iter()
            .map(|(key, path)| {
                let dir = SharedDir::folder(path.into(), false);
                (ShareKey::new(*key).unwrap(), dir)
            })
            .collect(),
    )
}

async fn expect_qmp(seen: &mut mpsc::UnboundedReceiver<Seen>, command: &str) {
    assert_eq!(seen.recv().await, Some(Seen::Qmp(command.into())));
}

#[tokio::test]
async fn full_lifecycle_uses_qmp_and_the_control_channel() {
    let (launched, mut seen) = launch(Quirk::None).await;
    let mut vm = launched.unwrap();
    expect_qmp(&mut seen, "qmp_capabilities").await;
    expect_qmp(&mut seen, "query-status").await;
    assert_eq!(vm.nic_fds.len(), 1);

    vm.control.start().await.unwrap();
    expect_qmp(&mut seen, "cont").await;
    assert_eq!(vm.events.recv().await, Some(VmEvent::Running));
    // Starting twice is harmless.
    vm.control.start().await.unwrap();

    let usage = vm.control.usage().await.unwrap();
    expect_qmp(&mut seen, "query-blockstats").await;
    let pids: Vec<u32> = usage.processes.iter().map(|process| process.pid).collect();
    assert_eq!(
        pids,
        [std::process::id()],
        "the helper, and no QEMU among its children"
    );
    assert_eq!(
        usage.disk,
        Some(crate::DiskCounters {
            read_bytes: 512,
            written_bytes: 1024,
        })
    );

    vm.control.request_stop().await.unwrap();
    expect_qmp(&mut seen, "system_powerdown").await;

    let mut shares = ShareSet::default();
    let folder = tempfile::tempdir().unwrap();
    let folder = std::fs::canonicalize(folder.path()).unwrap();
    shares.0.insert(
        ShareKey::new("p-1").unwrap(),
        SharedDir {
            host_path: folder.clone(),
            read_only: true,
            conversations: None,
        },
    );
    vm.shares.apply(&shares).await.unwrap();
    assert_eq!(
        seen.recv().await,
        Some(Seen::Shares(json!([{
            "key": "p-1",
            "path": folder.to_str().unwrap(),
            "read_only": true,
        }])))
    );
    assert_eq!(vm.shares.guest_mounts().fs_type, "virtiofs");

    vm.control.force_stop().await.unwrap();
    assert_eq!(seen.recv().await, Some(Seen::ForceStop));
    assert_eq!(vm.events.recv().await, Some(VmEvent::GuestStopped));
}

#[tokio::test]
async fn rejects_a_helper_with_another_protocol() {
    let (launched, _seen) = launch(Quirk::WrongProtocol).await;
    assert!(matches!(
        launched,
        Err(VmError::ProtocolMismatch { found: 1, .. })
    ));
}

#[tokio::test]
async fn surfaces_configuration_errors() {
    let (launched, _seen) = launch(Quirk::RejectConfigure).await;
    assert!(matches!(launched, Err(VmError::ConfigRejected(message)) if message == "no"));
}

#[tokio::test]
async fn a_dying_helper_fails_the_launch_or_reports_a_crash() {
    let (launched, _seen) = launch(Quirk::DieAfterConfigure).await;
    match launched {
        Ok(mut vm) => {
            assert!(matches!(vm.events.recv().await, Some(VmEvent::Crashed(_))));
        }
        Err(VmError::StartFailed(message)) => {
            assert!(message.contains("the VM helper exited"), "{message}");
        }
        Err(error) => panic!("unexpected helper failure: {error}"),
    }
}

#[tokio::test]
async fn missing_descriptors_break_the_channel() {
    let (launched, _seen) = launch(Quirk::MissingDescriptors).await;
    assert!(matches!(launched, Err(VmError::ChannelClosed)));
}

#[tokio::test]
async fn an_oversized_frame_breaks_the_channel() {
    let (launched, _seen) = launch(Quirk::HugeFrame).await;
    assert!(launched.is_err());
}

#[tokio::test]
async fn a_qemu_that_is_already_running_is_refused() {
    let (launched, _seen) = launch(Quirk::QmpRunning).await;
    assert!(matches!(launched, Err(VmError::Protocol(_))));
}

#[tokio::test]
async fn dropping_the_handles_closes_the_helper_input() {
    let (launched, mut seen) = launch(Quirk::None).await;
    let vm = launched.unwrap();
    expect_qmp(&mut seen, "qmp_capabilities").await;
    expect_qmp(&mut seen, "query-status").await;
    drop(vm);
    assert_eq!(seen.recv().await, Some(Seen::InputClosed));
}

#[tokio::test]
async fn withdrawing_a_folder_waits_for_no_disk() {
    let (disk, looks) = FakeDisk::new(&["/silent"], Duration::from_secs(5));
    let exposed = folders(&[("p-1", "/withdrawn"), ("p-2", "/silent")]);
    let (vm, mut seen) = launch_sharing(Quirk::None, exposed, looks).await;

    let kept = folders(&[("p-2", "/silent")]);
    vm.shares.apply(&kept).await.unwrap();
    let sent = json!([{"key": "p-2", "path": "/silent", "read_only": false}]);
    assert_eq!(seen.recv().await, Some(Seen::Shares(sent)));
    assert!(disk.looked_at().is_empty());
}

#[tokio::test]
async fn a_set_with_a_folder_that_does_not_answer_is_not_sent() {
    let (_disk, looks) = FakeDisk::new(&["/silent"], Duration::from_millis(100));
    let exposed = folders(&[("p-1", "/a")]);
    let (vm, mut seen) = launch_sharing(Quirk::None, exposed.clone(), looks).await;

    let wanted = folders(&[("p-1", "/a"), ("p-2", "/silent"), ("p-3", "/b")]);
    let refused = vm.shares.apply(&wanted).await;
    assert!(matches!(
        refused,
        Err(VmError::Io { source, .. }) if source.to_string().starts_with("/silent did not answer")
    ));

    vm.shares.apply(&exposed).await.unwrap();
    let sent = json!([{"key": "p-1", "path": "/a", "read_only": false}]);
    assert_eq!(seen.recv().await, Some(Seen::Shares(sent)));
}

#[tokio::test]
async fn new_rules_for_a_conversation_view_need_no_look() {
    let view = |rules: &cm_conversations::Rules| {
        let dir = SharedDir {
            host_path: "/own".into(),
            read_only: false,
            conversations: Some(ConversationView {
                library: "/library".into(),
                rules: rules.clone(),
                origin_log: "/state/origins.jsonl".into(),
                account: "a-1".into(),
            }),
        };
        ShareSet(BTreeMap::from([(ShareKey::new("c").unwrap(), dir)]))
    };
    let (disk, looks) = FakeDisk::new(&["/own", "/library", "/state"], Duration::from_secs(5));
    let exposed = view(&cm_conversations::Rules::default());
    let (vm, mut seen) = launch_sharing(Quirk::None, exposed, looks).await;

    let rules = cm_conversations::Rules::new(vec![cm_conversations::Folder::new("/x", "/x")]);
    vm.shares.apply(&view(&rules)).await.unwrap();
    let Some(Seen::Shares(sent)) = seen.recv().await else {
        panic!("the helper did not get the new rules");
    };
    assert_eq!(sent[0]["conversations"]["rules"], json!(rules));
    assert!(disk.looked_at().is_empty());
}

#[test]
fn linux_hands_back_every_free_block_that_fills_a_page_of_the_mac() {
    let caps = QemuHypervisor::new(MacAssets {
        helper: "/app/cm-vmhelper".into(),
        qemu: "/app/cm-sandbox".into(),
        firmware: "/app/code.fd".into(),
        variables_template: "/app/vars.fd".into(),
        guest_bridge: "/app/cm-guest-bridge".into(),
    })
    .caps();
    let mut getconf = std::process::Command::new("getconf");
    let page = cm_platform::std_child_output(getconf.arg("PAGESIZE")).unwrap();
    let page: u32 = String::from_utf8(page.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert_eq!(4096 << caps.reporting_order, page);
}

#[tokio::test]
async fn after_a_refusal_only_what_the_helper_kept_is_certain() {
    let (disk, looks) = FakeDisk::new(&[], Duration::from_secs(5));
    let exposed = folders(&[("p-1", "/kept"), ("p-2", "/withdrawn")]);
    let (vm, _seen) = launch_sharing(Quirk::RefuseShares, exposed, looks).await;

    let refused = vm
        .shares
        .apply(&folders(&[("p-1", "/kept"), ("p-3", "/new")]))
        .await;
    assert!(matches!(refused, Err(VmError::OperationFailed { message, .. }) if message == "no"));
    assert_eq!(disk.looked_at(), ["/new"]);

    let all = folders(&[("p-1", "/kept"), ("p-2", "/withdrawn"), ("p-3", "/new")]);
    assert!(vm.shares.apply(&all).await.is_err());
    assert_eq!(disk.looked_at(), ["/new", "/withdrawn"]);
}
