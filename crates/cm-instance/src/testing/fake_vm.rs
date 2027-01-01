//! A fake `Hypervisor`: no VM, but the same contract as the real backend.
//!
//! - `launch` reads the seed like cloud-init would (host key, user, client key).
//! - `start` proves the gateway is already attached by asking it for its MAC (ARP).
//! - vsock port 22 serves an in-process russh "guest" (`fake_guest`).
//! - Stops and crashes arrive as `VmEvent`s; dropping the control is a kill.

use std::io::Read;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use cm_vm::{
    FileShareProvider, GuestChannel, GuestShareLayout, GuestStream, Hypervisor, HypervisorCaps,
    LaunchedVm, SeedFormat, ShareSet, VmControl, VmError, VmEvent, VmSpec,
};
use russh::keys::{PrivateKey, PublicKey};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio::task::AbortHandle;
use tokio::time::Instant;

use super::fake_guest::{self, GuestOs};

/// Unlike any platform's, so a script that has it got it from `caps()`.
pub const FAKE_REPORTING_ORDER: u32 = 3;

/// How the next launched VM behaves.
#[derive(Debug, Clone, Default)]
pub struct Behavior {
    /// SSH refuses connections for this long after `start`.
    pub ssh_delay: Duration,
    /// SSH never answers.
    pub ssh_never: bool,
    /// sshd presents a key that is not the one in the seed.
    pub foreign_host_key: bool,
    /// `systemctl poweroff` and ACPI requests are accepted but nothing happens.
    pub is_stuck: bool,
}

#[derive(Default)]
pub struct FakeHypervisor {
    pub behavior: Mutex<Behavior>,
    /// What lives on the disk: survives reboots like a real one.
    pub os: Arc<Mutex<GuestOs>>,
    pub vms: Mutex<Vec<Arc<FakeVm>>>,
    /// When Linux hands freed memory back, as `caps()` reports it.
    pub memory_return: Mutex<cm_vm::MemoryReturn>,
}

impl FakeHypervisor {
    pub fn launches(&self) -> usize {
        self.vms.lock().unwrap().len()
    }

    pub fn last_vm(&self) -> Arc<FakeVm> {
        Arc::clone(self.vms.lock().unwrap().last().expect("a VM was launched"))
    }
}

#[async_trait]
impl Hypervisor for FakeHypervisor {
    fn caps(&self) -> HypervisorCaps {
        HypervisorCaps {
            runtime_share_updates: true,
            seed_format: SeedFormat::NoCloudFat,
            max_mtu: 1500,
            memory_return: *self.memory_return.lock().unwrap(),
            reporting_order: FAKE_REPORTING_ORDER,
        }
    }

    async fn prepare(&self, spec: &VmSpec) -> Result<(), VmError> {
        if spec.root_disk.exists() && spec.seed_disk.exists() {
            Ok(())
        } else {
            Err(VmError::ConfigRejected("missing disk or seed".into()))
        }
    }

    async fn launch(&self, spec: VmSpec) -> Result<LaunchedVm, VmError> {
        let seed = read_seed(&spec.seed_disk);
        let behavior = self.behavior.lock().unwrap().clone();
        let host_key = if behavior.foreign_host_key {
            cm_guest::keys::generate_ed25519("impostor").unwrap()
        } else {
            seed.host_key
        };
        let (ours, theirs) = tokio::io::duplex(64 * 1024);
        let (events, event_receiver) = mpsc::channel(32);
        let vm = Arc::new(FakeVm {
            behavior,
            mac: spec.nics[0].mac.octets(),
            hardware: spec.hardware.clone(),
            state_dir: spec.state_dir.clone(),
            hidden: spec.hidden.clone(),
            nic: FakeNic::new(ours),
            events: Mutex::new(Some(events)),
            started_at: Mutex::new(None),
            gateway_answered_before_start: Mutex::new(None),
            stopped: AtomicBool::new(false),
            killed: AtomicBool::new(false),
            force_stops: AtomicUsize::new(0),
            acpi_stops: AtomicUsize::new(0),
            share_sets: Mutex::new(vec![spec.shares.clone()]),
            admitted_after: Mutex::new(None),
            refuses_shares: AtomicBool::new(false),
            usage_reads: AtomicUsize::new(0),
            connections: Mutex::new(Vec::new()),
            asked_ssh: AtomicUsize::new(0),
            stands_still: AtomicBool::new(false),
            refuses_ssh: AtomicBool::new(false),
            refused_ssh: AtomicUsize::new(0),
            os: Arc::clone(&self.os),
            host_key,
            client_key: seed.client_key,
            user: seed.user,
        });
        self.vms.lock().unwrap().push(Arc::clone(&vm));
        Ok(LaunchedVm {
            control: Box::new(FakeControl(Arc::clone(&vm))),
            nic_fds: vec![cm_vm::NicTransport::Stream(GuestStream::new(theirs))],
            guest: Arc::new(FakeGuestChannel(Arc::clone(&vm))),
            shares: Arc::new(FakeShares(vm)),
            events: event_receiver,
        })
    }
}

struct FakeNic {
    read: tokio::sync::Mutex<tokio::io::ReadHalf<tokio::io::DuplexStream>>,
    write: tokio::sync::Mutex<tokio::io::WriteHalf<tokio::io::DuplexStream>>,
}
impl FakeNic {
    fn new(stream: tokio::io::DuplexStream) -> Self {
        let (read, write) = tokio::io::split(stream);
        Self {
            read: tokio::sync::Mutex::new(read),
            write: tokio::sync::Mutex::new(write),
        }
    }
    async fn send(&self, bytes: &[u8]) -> std::io::Result<usize> {
        let mut write = self.write.lock().await;
        write.write_u32(bytes.len() as u32).await?;
        write.write_all(bytes).await?;
        Ok(bytes.len())
    }
    async fn recv(&self, bytes: &mut [u8]) -> std::io::Result<usize> {
        let mut read = self.read.lock().await;
        let length = read.read_u32().await? as usize;
        if length > bytes.len() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "test Ethernet frame too large",
            ));
        }
        read.read_exact(&mut bytes[..length]).await?;
        Ok(length)
    }
}

pub struct FakeVm {
    behavior: Behavior,
    mac: [u8; 6],
    /// The machine profile this launch was given, if any.
    pub hardware: Option<cm_model::HardwareProfile>,
    /// Where this launch keeps its firmware variables, locks and logs.
    pub state_dir: PathBuf,
    /// The host folders this launch keeps out of Linux's sight, fixed for its life.
    pub hidden: Vec<PathBuf>,
    /// The guest's end of the network interface.
    nic: FakeNic,
    events: Mutex<Option<mpsc::Sender<VmEvent>>>,
    started_at: Mutex<Option<Instant>>,
    pub gateway_answered_before_start: Mutex<Option<bool>>,
    pub stopped: AtomicBool,
    /// The control was dropped: the helper would have been killed.
    pub killed: AtomicBool,
    pub force_stops: AtomicUsize,
    pub acpi_stops: AtomicUsize,
    pub share_sets: Mutex<Vec<ShareSet>>,
    /// How many commands Linux had run when it was let at its folders; `None` until then.
    pub admitted_after: Mutex<Option<usize>>,
    /// Every share update fails, as with a helper that no longer answers.
    pub refuses_shares: AtomicBool,
    /// How many times usage was read; each read finds the disk 1 MiB further on.
    pub usage_reads: AtomicUsize,
    connections: Mutex<Vec<Connection>>,
    /// How many connections to its sshd were asked for, whatever became of them.
    pub asked_ssh: AtomicUsize,
    /// New connections are answered only once this is over; those that are there live on.
    pub stands_still: AtomicBool,
    /// Its sshd takes no new connection; those that are there live on.
    pub refuses_ssh: AtomicBool,
    /// How many it refused so.
    pub refused_ssh: AtomicUsize,
    pub os: Arc<Mutex<GuestOs>>,
    pub host_key: PrivateKey,
    pub client_key: PublicKey,
    pub user: String,
}

/// One SSH connection to Linux.
struct Connection {
    /// Carries its bytes: aborted, both ends find the connection broken. russh runs its server
    /// on a task of its own, which does not end with the one that waits for it.
    line: AbortHandle,
    attached: Arc<AtomicUsize>,
}

impl FakeVm {
    /// The guest powers itself off.
    pub fn power_off(&self) {
        self.end(Some(VmEvent::GuestStopped));
    }

    /// QEMU stops with an error.
    pub fn crash(&self, reason: &str) {
        self.end(Some(VmEvent::Crashed(reason.into())));
    }

    pub fn is_stuck(&self) -> bool {
        self.behavior.is_stuck
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    /// Every connection to Linux drops, as when its sshd restarts; new ones work.
    pub fn drop_connections(&self) {
        for connection in self.connections.lock().unwrap().drain(..) {
            connection.line.abort();
        }
    }

    /// Of the SSH connections that are up, the one made first at the front: how many
    /// `cm-mcp attach` each carries.
    pub fn attached(&self) -> Vec<usize> {
        let mut connections = self.connections.lock().unwrap();
        connections.retain(|connection| !connection.line.is_finished());
        let attached = connections.iter();
        attached
            .map(|connection| connection.attached.load(Ordering::SeqCst))
            .collect()
    }

    /// Breaks the connection at `index` of [`Self::attached`]; the others live on.
    pub fn drop_connection(&self, index: usize) {
        self.connections.lock().unwrap()[index].line.abort();
    }

    fn end(&self, event: Option<VmEvent>) {
        if self.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        self.drop_connections();
        let sender = self.events.lock().unwrap().take();
        if let (Some(sender), Some(event)) = (sender, event) {
            let _ = sender.try_send(event);
        }
    }

    /// Sends an ARP request for the gateway and waits up to 2 s for the answer.
    pub async fn gateway_answers(&self) -> bool {
        let mut request = Vec::with_capacity(42);
        request.extend_from_slice(&[0xff; 6]);
        request.extend_from_slice(&self.mac);
        request.extend_from_slice(&[0x08, 0x06, 0, 1, 0x08, 0, 6, 4, 0, 1]);
        request.extend_from_slice(&self.mac);
        request.extend_from_slice(&Ipv4Addr::new(10, 98, 0, 2).octets());
        request.extend_from_slice(&[0; 6]);
        request.extend_from_slice(&Ipv4Addr::new(10, 98, 0, 1).octets());
        if self.nic.send(&request).await.is_err() {
            return false;
        }
        let mut frame = [0u8; 1600];
        let reply = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let Ok(length) = self.nic.recv(&mut frame).await else {
                    return false;
                };
                let is_arp_reply =
                    length >= 42 && frame[12..14] == [0x08, 0x06] && frame[20..22] == [0, 2];
                if is_arp_reply && frame[28..32] == [10, 98, 0, 1] {
                    return true;
                }
            }
        });
        reply.await.unwrap_or(false)
    }

    /// Asks the gateway's DNS for `name` (type A) like Linux would, and returns the reply's
    /// RCODE, or `None` after 5 s without one. A query the gateway cannot answer from its
    /// cache goes through the account's proxy, so tests can see which proxy, if any, it used.
    pub async fn ask_dns(&self, name: &str) -> Option<u8> {
        const GUEST_PORT: u16 = 53_053;
        let frame = dns_query_frame(self.mac, GUEST_PORT, name);
        self.nic.send(&frame).await.ok()?;
        let mut buffer = [0u8; 1600];
        let reply = async {
            loop {
                let length = self.nic.recv(&mut buffer).await.ok()?;
                if let Some(code) = dns_reply_code(&buffer[..length], GUEST_PORT) {
                    return Some(code);
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(5), reply)
            .await
            .ok()
            .flatten()
    }
}

const GUEST_IP: [u8; 4] = [10, 98, 0, 2];
const GATEWAY_IP: [u8; 4] = [10, 98, 0, 1];
const DNS_PORT: u16 = 53;

/// An Ethernet frame with one UDP DNS query from the guest to the gateway, sent to the
/// broadcast MAC so the gateway's own MAC need not be known.
fn dns_query_frame(guest_mac: [u8; 6], port: u16, name: &str) -> Vec<u8> {
    let mut query = vec![0x12, 0x34, 0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in name.split('.').filter(|label| !label.is_empty()) {
        query.push(u8::try_from(label.len()).unwrap());
        query.extend_from_slice(label.as_bytes());
    }
    query.extend_from_slice(&[0, 0, 1, 0, 1]);
    let udp_len = u16::try_from(8 + query.len()).unwrap();
    let ip_len = 20 + udp_len;
    let mut frame = Vec::with_capacity(14 + usize::from(ip_len));
    frame.extend_from_slice(&[0xff; 6]);
    frame.extend_from_slice(&guest_mac);
    frame.extend_from_slice(&[0x08, 0x00]);
    let mut header = [0u8; 20];
    header[0] = 0x45;
    header[2..4].copy_from_slice(&ip_len.to_be_bytes());
    header[6] = 0x40;
    header[8] = 64;
    header[9] = 17;
    header[12..16].copy_from_slice(&GUEST_IP);
    header[16..20].copy_from_slice(&GATEWAY_IP);
    let checksum = ipv4_checksum(&header);
    header[10..12].copy_from_slice(&checksum.to_be_bytes());
    frame.extend_from_slice(&header);
    frame.extend_from_slice(&port.to_be_bytes());
    frame.extend_from_slice(&DNS_PORT.to_be_bytes());
    frame.extend_from_slice(&udp_len.to_be_bytes());
    // No UDP checksum, which IPv4 allows.
    frame.extend_from_slice(&[0, 0]);
    frame.extend_from_slice(&query);
    frame
}

fn ipv4_checksum(header: &[u8; 20]) -> u16 {
    let sum: u32 = header
        .chunks(2)
        .map(|word| u32::from(u16::from_be_bytes([word[0], word[1]])))
        .sum();
    let folded = (sum & 0xffff) + (sum >> 16);
    !u16::try_from((folded & 0xffff) + (folded >> 16)).unwrap()
}

/// The RCODE of a DNS reply from the gateway to `port`, if `frame` is one.
fn dns_reply_code(frame: &[u8], port: u16) -> Option<u8> {
    let ip = frame.get(14..)?;
    if frame.get(12..14)? != [0x08, 0x00] || ip.first()? >> 4 != 4 || *ip.get(9)? != 17 {
        return None;
    }
    if ip.get(12..16)? != GATEWAY_IP {
        return None;
    }
    let udp = ip.get(usize::from(ip[0] & 0x0f) * 4..)?;
    if udp.get(0..2)? != DNS_PORT.to_be_bytes() || udp.get(2..4)? != port.to_be_bytes() {
        return None;
    }
    udp.get(8 + 3).map(|flags| flags & 0x0f)
}

struct FakeControl(Arc<FakeVm>);

#[async_trait]
impl VmControl for FakeControl {
    async fn start(&self) -> Result<(), VmError> {
        let answered = self.0.gateway_answers().await;
        *self.0.gateway_answered_before_start.lock().unwrap() = Some(answered);
        *self.0.started_at.lock().unwrap() = Some(Instant::now());
        if let Some(events) = self.0.events.lock().unwrap().as_ref() {
            let _ = events.try_send(VmEvent::Running);
        }
        Ok(())
    }

    async fn request_stop(&self) -> Result<(), VmError> {
        self.0.acpi_stops.fetch_add(1, Ordering::SeqCst);
        if self.0.behavior.is_stuck {
            return Ok(());
        }
        let vm = Arc::clone(&self.0);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            vm.power_off();
        });
        Ok(())
    }

    async fn force_stop(&self) -> Result<(), VmError> {
        self.0.force_stops.fetch_add(1, Ordering::SeqCst);
        // Like the helper: a forced stop has no event of its own; the channel just closes.
        self.0.end(None);
        Ok(())
    }

    /// The test process stands in for QEMU.
    async fn usage(&self) -> Result<cm_vm::VmUsage, VmError> {
        if self.0.is_stopped() {
            return Err(VmError::ChannelClosed);
        }
        let reads = self.0.usage_reads.fetch_add(1, Ordering::SeqCst) as u64 + 1;
        let process =
            cm_platform::ProcessIdentity::of(std::process::id()).map_err(|source| VmError::Io {
                context: "reading the test process",
                source,
            })?;
        Ok(cm_vm::VmUsage {
            processes: process.into_iter().collect(),
            disk: Some(cm_vm::DiskCounters {
                read_bytes: reads << 20,
                written_bytes: reads << 19,
            }),
        })
    }
}

impl Drop for FakeControl {
    fn drop(&mut self) {
        self.0.killed.store(true, Ordering::SeqCst);
        self.0.end(None);
    }
}

struct FakeGuestChannel(Arc<FakeVm>);

#[async_trait]
impl GuestChannel for FakeGuestChannel {
    async fn connect(&self, port: u32) -> Result<GuestStream, VmError> {
        let refuse = |message: &str| VmError::GuestConnect {
            port,
            message: message.into(),
        };
        let vm = &self.0;
        vm.asked_ssh.fetch_add(1, Ordering::SeqCst);
        while vm.stands_still.load(Ordering::SeqCst) && !vm.is_stopped() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        if port != 22 || vm.is_stopped() {
            return Err(refuse("nothing listens"));
        }
        let started_at = *vm.started_at.lock().unwrap();
        let is_up = started_at.is_some_and(|at| at.elapsed() >= vm.behavior.ssh_delay);
        if vm.behavior.ssh_never || !is_up {
            return Err(refuse("Connection reset by peer"));
        }
        if vm.refuses_ssh.load(Ordering::SeqCst) {
            vm.refused_ssh.fetch_add(1, Ordering::SeqCst);
            // A real one takes a moment too; others may come to wait for it meanwhile.
            tokio::time::sleep(Duration::from_millis(100)).await;
            return Err(refuse("Connection reset by peer"));
        }
        let (client_io, mut near) = tokio::io::duplex(1 << 16);
        let (mut far, server_io) = tokio::io::duplex(1 << 16);
        let attached = Arc::new(AtomicUsize::new(0));
        let serving = fake_guest::serve(Arc::clone(vm), server_io, Arc::clone(&attached));
        tokio::spawn(serving);
        let line = tokio::spawn(async move {
            let _ = tokio::io::copy_bidirectional(&mut near, &mut far).await;
        });
        let line = line.abort_handle();
        let connection = Connection { line, attached };
        vm.connections.lock().unwrap().push(connection);
        Ok(GuestStream::new(client_io))
    }
}

struct FakeShares(Arc<FakeVm>);

#[async_trait]
impl FileShareProvider for FakeShares {
    fn guest_mounts(&self) -> GuestShareLayout {
        GuestShareLayout {
            fs_type: "virtiofs".into(),
            source: "cm".into(),
            root: "/mnt/cm".into(),
        }
    }

    /// Like the real backend: every folder must still be a canonical directory.
    async fn apply(&self, shares: &ShareSet) -> Result<(), VmError> {
        if self.0.refuses_shares.load(Ordering::SeqCst) {
            return Err(VmError::ChannelClosed);
        }
        for dir in shares.0.values() {
            let is_canonical = std::fs::canonicalize(&dir.host_path)
                .is_ok_and(|path| path == dir.host_path && path.is_dir());
            if !is_canonical {
                return Err(VmError::InvalidSpec(format!(
                    "shared folder {} is not a canonical directory",
                    dir.host_path.display()
                )));
            }
        }
        self.0.share_sets.lock().unwrap().push(shares.clone());
        Ok(())
    }

    fn admit_guest(&self) {
        let commands = self.0.os.lock().unwrap().commands.len();
        *self.0.admitted_after.lock().unwrap() = Some(commands);
    }
}

struct Seed {
    host_key: PrivateKey,
    client_key: PublicKey,
    user: String,
}

/// What cloud-init would take from the NoCloud seed.
fn read_seed(path: &Path) -> Seed {
    let file = std::fs::File::open(path).unwrap();
    let volume = fatfs::FileSystem::new(file, fatfs::FsOptions::new()).unwrap();
    let mut text = String::new();
    volume
        .root_dir()
        .open_file("user-data")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    let json: serde_json::Value =
        serde_json::from_str(text.strip_prefix("#cloud-config\n").unwrap()).unwrap();
    let user = &json["users"][0];
    Seed {
        host_key: PrivateKey::from_openssh(json["ssh_keys"]["ed25519_private"].as_str().unwrap())
            .unwrap(),
        client_key: PublicKey::from_openssh(user["ssh_authorized_keys"][0].as_str().unwrap())
            .unwrap(),
        user: user["name"].as_str().unwrap().to_owned(),
    }
}
