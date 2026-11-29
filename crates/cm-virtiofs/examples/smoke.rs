//! Runs the device against a real QEMU, with a handler that answers every FUSE request with
//! ENOSYS. Each request is printed, so a driver script can check that the guest's FUSE_INIT
//! arrived and that a second round works after a reboot.
//!
//! Usage, from a directory with `code.fd`, `vars.fd`, `disk.raw` and `seed.img`:
//!
//! ```text
//! smoke <path to QEMU, e.g. target/debug/cm-sandbox> [--fs-first] [extra QEMU arguments...]
//! ```
//!
//! It creates `con.sock` (the guest's console) and `qemu.out`, and exits when QEMU does. The
//! exit code says whether `serve` ended cleanly. `--fs-first` puts the device ahead of the disk in
//! the boot order, which makes the firmware drive it before Linux does.
//!
//! QEMU 11.1.0 as released cannot start any vhost-user device on macOS: after SET_VRING_KICK it
//! writes to the read end of its notifier pipe and gives up, printing `vhost_set_vring_kick
//! failed: Bad file descriptor` to `qemu.out`. The guest's requests then never reach this side.

use std::fs::File;
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::process::{Command, ExitCode};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Instant;

use cm_virtiofs::vhost_user::{DeviceConfig, serve};
use cm_virtiofs::{Handler, ReplyBody, RequestBody};
use nix::fcntl::{FcntlArg, FdFlag, fcntl};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

const FUSE_FORGET: u32 = 2;
const FUSE_INIT: u32 = 26;
const FUSE_BATCH_FORGET: u32 = 42;
/// ENOSYS as the guest's Linux kernel numbers it.
const LINUX_ENOSYS: i32 = 38;
const FUSE_IN_HEADER_SIZE: usize = 40;
const FUSE_OUT_HEADER_SIZE: u32 = 16;

const MACHINE_ARGUMENTS: &[&str] = &[
    "-no-user-config",
    "-nodefaults",
    "-display",
    "none",
    "-monitor",
    "none",
    "-accel",
    "hvf",
    "-cpu",
    "host",
    "-machine",
    "virt,memory-backend=mem",
    "-smp",
    "4",
    "-m",
    "2048",
    "-object",
    "memory-backend-shm,id=mem,size=2048M",
    "-drive",
    "if=pflash,unit=0,format=raw,readonly=on,file=code.fd",
    "-drive",
    "if=pflash,unit=1,format=raw,file=vars.fd",
    "-drive",
    "if=none,id=root,format=raw,cache=writeback,file=disk.raw",
    "-drive",
    "if=none,id=seed,format=raw,readonly=on,file=seed.img",
    "-device",
    "virtio-blk-pci,drive=seed",
    "-device",
    "virtio-rng-pci",
    "-device",
    "virtio-serial-pci",
    "-chardev",
    "socket,id=con,path=con.sock,server=on,wait=off,logfile=hvc.log",
    "-device",
    "virtconsole,chardev=con",
    "-chardev",
    "file,id=uart,path=uart.log",
    "-serial",
    "chardev:uart",
];

#[derive(Default)]
struct EnosysHandler {
    init_requests: AtomicU64,
    other_requests: AtomicU64,
}

impl Handler for EnosysHandler {
    fn handle(&self, request: &mut dyn RequestBody, reply: &mut dyn ReplyBody) -> bool {
        let total = request.remaining();
        let mut header = [0u8; FUSE_IN_HEADER_SIZE];
        if let Err(error) = request.read_exact(&mut header) {
            println!("fuse short request of {total} bytes: {error}");
            return false;
        }
        let opcode = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
        let unique = &header[8..16];
        let capacity = reply.capacity();
        println!(
            "fuse opcode={opcode} request_bytes={total} reply_capacity={capacity} thread={:?}",
            thread::current().name().unwrap_or("?"),
        );
        if opcode == FUSE_INIT {
            self.init_requests.fetch_add(1, Ordering::Relaxed);
        } else {
            self.other_requests.fetch_add(1, Ordering::Relaxed);
        }
        if opcode == FUSE_FORGET || opcode == FUSE_BATCH_FORGET {
            return false;
        }
        let mut out = Vec::with_capacity(FUSE_OUT_HEADER_SIZE as usize);
        out.extend_from_slice(&FUSE_OUT_HEADER_SIZE.to_le_bytes());
        out.extend_from_slice(&(-LINUX_ENOSYS).to_le_bytes());
        out.extend_from_slice(unique);
        if let Err(error) = reply.write_all(&out) {
            println!("fuse reply failed: {error}");
            return false;
        }
        true
    }
}

/// Prints the device's log lines; the crate has no subscriber of its own to lean on here.
struct PrintSubscriber {
    start: Instant,
}

#[derive(Default)]
struct Fields(String);

impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.0.push_str(&format!(" {}={value:?}", field.name()));
    }
}

impl Subscriber for PrintSubscriber {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut fields = Fields::default();
        event.record(&mut fields);
        let elapsed = self.start.elapsed().as_secs_f32();
        println!("{elapsed:8.3} {}{}", event.metadata().level(), fields.0);
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

fn qemu_command(qemu: &str, socket_fd: i32, is_fs_first: bool, extra: &[String]) -> Command {
    // Without a boot index the firmware leaves the device alone, as it does in the real VM.
    let (disk_order, fs_order) = if is_fs_first {
        (1, ",bootindex=0")
    } else {
        (0, "")
    };
    let mut command = Command::new(qemu);
    command
        .args(MACHINE_ARGUMENTS)
        .arg("-device")
        .arg(format!("virtio-blk-pci,drive=root,bootindex={disk_order}"))
        .arg("-chardev")
        .arg(format!("socket,id=vfs,fd={socket_fd}"))
        .arg("-device")
        .arg(format!(
            "vhost-user-fs-pci,chardev=vfs,tag=cm,queue-size=1024{fs_order}"
        ))
        .args(extra);
    command
}

fn run(qemu: &str, is_fs_first: bool, extra: &[String]) -> io::Result<ExitCode> {
    let (ours, theirs) = UnixStream::pair()?;
    // QEMU inherits this one descriptor.
    fcntl(&theirs, FcntlArg::F_SETFD(FdFlag::empty()))?;

    let log = File::create("qemu.out")?;
    let mut child = qemu_command(qemu, theirs.as_raw_fd(), is_fs_first, extra)
        .stdout(log.try_clone()?)
        .stderr(log)
        .spawn()?;
    drop(theirs);
    println!("qemu pid {}", child.id());
    io::stdout().flush()?;

    let handler = Arc::new(EnosysHandler::default());
    let server = {
        let handler = Arc::clone(&handler) as Arc<dyn Handler>;
        thread::spawn(move || serve(ours, handler, DeviceConfig::default()))
    };
    let status = child.wait()?;
    println!("qemu exit {status}");
    let result = server
        .join()
        .map_err(|_| io::Error::other("serve panicked"))?;
    println!(
        "serve returned {result:?}; init={} other={}",
        handler.init_requests.load(Ordering::Relaxed),
        handler.other_requests.load(Ordering::Relaxed),
    );
    Ok(if result.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn main() -> io::Result<ExitCode> {
    let mut arguments = std::env::args().skip(1);
    let Some(qemu) = arguments.next() else {
        eprintln!("usage: smoke <qemu> [--fs-first] [extra qemu arguments...]");
        return Ok(ExitCode::FAILURE);
    };
    let mut extra: Vec<String> = arguments.collect();
    let is_fs_first = extra
        .first()
        .is_some_and(|argument| argument == "--fs-first");
    if is_fs_first {
        extra.remove(0);
    }
    let subscriber = PrintSubscriber {
        start: Instant::now(),
    };
    tracing::subscriber::set_global_default(subscriber).map_err(io::Error::other)?;
    run(&qemu, is_fs_first, &extra)
}
