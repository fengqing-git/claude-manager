//! The helper's life: greet, configure, start QEMU, then wait for the first thing that ends it.
//! Fail-closed: losing the daemon or a signal stops the VM at once, and the helper never
//! restarts anything.
#![allow(unsafe_code)]

use std::io::{self, Write};
use std::os::fd::{AsFd, FromRawFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ExitCode, ExitStatus};
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use cm_virtiofs::fuse::FuseServer;
use cm_virtiofs::tree::{Conversations, Owner, Share, SharedTree};
use cm_virtiofs::vhost_user::{self, DeviceConfig};
use cm_vmhelper::protocol::{
    ConfigureRequest, DaemonMessage, HelperMessage, PROTOCOL_VERSION, ShareConfig,
};
use nix::sys::signal::{
    SaFlags, SigAction, SigHandler, SigSet, SigmaskHow, Signal, kill, sigaction, signal,
    sigprocmask,
};
use nix::unistd::Pid;

use crate::console::{self, Log, Tail};
use crate::control::{Reader, Writer};
use crate::lock::VmLock;
use crate::qemu::{self, Started};

const STOP_DEADLINE: Duration = Duration::from_secs(5);

/// For the panic hook, which must stop the VM from whichever thread panicked.
static QEMU_PID: AtomicI32 = AtomicI32::new(0);

enum Event {
    ForceStop { req: u64 },
    DaemonGone(Option<io::Error>),
    QemuExited(io::Result<ExitStatus>),
    Signal,
    DeviceFailed(io::Error),
}

pub(crate) fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_writer(io::stderr)
        .with_ansi(false)
        .with_max_level(tracing::Level::INFO)
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["--version"] => {
            println!("{PROTOCOL_VERSION}");
            ExitCode::SUCCESS
        }
        ["--stop-orphan", lock_path, qemu] => {
            match VmLock::stop_orphan_of(Path::new(lock_path), Path::new(qemu)) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    tracing::warn!(%error, "cannot look for a QEMU left behind");
                    ExitCode::FAILURE
                }
            }
        }
        ["--control-fd", "0"] => match run() {
            Ok(code) => code,
            Err(error) => {
                tracing::error!(%error, "the VM helper failed");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!(
                "usage: cm-vmhelper --control-fd 0 | --version | --stop-orphan <lock> <qemu>"
            );
            ExitCode::from(64)
        }
    }
}

fn run() -> io::Result<ExitCode> {
    if nix::unistd::geteuid().is_root() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the VM helper does not run as root",
        ));
    }
    // SAFETY: SIG_IGN installs no handler code, and no other thread exists yet.
    unsafe { signal(Signal::SIGPIPE, SigHandler::SigIgn) }.map_err(io::Error::from)?;
    let signals = stop_signals();
    // Delivered to the waiting thread below, and never to a thread doing guest work.
    sigprocmask(SigmaskHow::SIG_BLOCK, Some(&signals), None).map_err(io::Error::from)?;

    // SAFETY: the daemon starts the helper with its control socket as fd 0, owned only here.
    let control = unsafe { std::os::fd::OwnedFd::from_raw_fd(0) };
    nix::fcntl::fcntl(
        control.as_fd(),
        nix::fcntl::FcntlArg::F_SETFD(nix::fcntl::FdFlag::FD_CLOEXEC),
    )
    .map_err(io::Error::from)?;
    let control = UnixStream::from(control);
    let writer = Arc::new(Writer::new(control.try_clone()?));
    writer.send(&HelperMessage::Hello {
        protocol: PROTOCOL_VERSION,
        helper_version: env!("CARGO_PKG_VERSION").to_owned(),
        pid: std::process::id(),
    })?;

    let mut reader = Reader::new(control);
    let request = match reader.next_message()? {
        Some(DaemonMessage::Configure(request)) => request,
        // No daemon, no VM.
        None => return Ok(ExitCode::SUCCESS),
        Some(_) => return Err(io::Error::other("the first message must be configure")),
    };
    let running = match configure(&request, &writer) {
        Ok(running) => running,
        Err(error) => {
            writer.send(&HelperMessage::ConfigError {
                message: error.to_string(),
            })?;
            return Ok(ExitCode::SUCCESS);
        }
    };
    Ok(supervise(running, reader, writer, signals))
}

fn stop_signals() -> SigSet {
    let mut signals = SigSet::empty();
    signals.add(Signal::SIGTERM);
    signals.add(Signal::SIGINT);
    signals.add(Signal::SIGHUP);
    signals
}

struct Running {
    child: Child,
    _chassis: Option<qemu::ChassisTable>,
    tree: Arc<SharedTree>,
    tail: Arc<Tail>,
    /// Kept open for the helper's life; see [`Writer::send_with_descriptors`].
    _sent: [std::os::fd::OwnedFd; 3],
    filesystem: UnixStream,
    console: UnixStream,
    uart: UnixStream,
    stderr: std::process::ChildStderr,
    log: Arc<Log>,
    /// Holds the lock for the helper's life too.
    _lock: VmLock,
}

fn configure(request: &ConfigureRequest, writer: &Writer) -> io::Result<Running> {
    if request.protocol != PROTOCOL_VERSION {
        return Err(io::Error::other(format!(
            "protocol {} is not {PROTOCOL_VERSION}",
            request.protocol
        )));
    }
    let qemu_path = std::fs::canonicalize(&request.qemu)?;
    let lock = VmLock::acquire(Path::new(&request.lock_path), &qemu_path)?;
    let owner = Owner {
        uid: request.owner_uid,
        gid: request.owner_gid,
    };
    let hidden = request.hidden.iter().map(PathBuf::from).collect();
    let tree = SharedTree::with_hidden(owner, hidden);
    tree.replace(shares_from(&request.shares))?;
    let log = Log::open(Path::new(&request.console_log))?;
    let Started {
        child,
        ethernet,
        management,
        qmp,
        filesystem,
        console,
        uart,
        stderr,
        chassis,
    } = qemu::start(request, lock.share()?)?;
    let pid = i32::try_from(child.id()).map_err(io::Error::other)?;
    QEMU_PID.store(pid, Ordering::SeqCst);
    install_crash_handlers();
    // QEMU is running: from here on, a failure must not leave it behind.
    let announced = lock.record_owner(child.id()).and_then(|()| {
        writer.send_with_descriptors(
            &HelperMessage::Configured,
            &[ethernet.as_fd(), management.as_fd(), qmp.as_fd()],
        )
    });
    if let Err(error) = announced {
        stop_qemu();
        return Err(error);
    }
    Ok(Running {
        child,
        _chassis: chassis,
        tree,
        tail: Arc::new(Tail::default()),
        _sent: [ethernet, management, qmp],
        filesystem,
        console,
        uart,
        stderr,
        log,
        _lock: lock,
    })
}

fn shares_from(shares: &[ShareConfig]) -> Vec<Share> {
    shares
        .iter()
        .map(|share| Share {
            key: share.key.clone(),
            path: share.path.clone().into(),
            read_only: share.read_only,
            conversations: share.conversations.as_ref().map(|view| Conversations {
                library: view.library.clone().into(),
                rules: view.rules.clone(),
                origin_log: view.origin_log.clone().into(),
                account: view.account.clone(),
            }),
        })
        .collect()
}

fn stop_qemu() {
    let pid = QEMU_PID.load(Ordering::SeqCst);
    if pid > 0 {
        let _ = kill(Pid::from_raw(pid), Signal::SIGKILL);
    }
}

/// QEMU must not outlive a helper that dies of a bug. Stops it first: reporting can fail too.
fn install_crash_handlers() {
    std::panic::set_hook(Box::new(|info| {
        stop_qemu();
        let _ = writeln!(io::stderr(), "the VM helper panicked: {info}");
        std::process::abort();
    }));
    let action = SigAction::new(
        SigHandler::Handler(on_fatal_signal),
        SaFlags::SA_ONSTACK | SaFlags::SA_RESETHAND,
        SigSet::empty(),
    );
    for fatal in [
        Signal::SIGSEGV,
        Signal::SIGBUS,
        Signal::SIGABRT,
        Signal::SIGILL,
    ] {
        // SAFETY: the handler only calls kill and raise, which are async-signal-safe.
        if let Err(error) = unsafe { sigaction(fatal, &action) } {
            tracing::warn!(%error, "cannot watch for a fatal signal");
        }
    }
}

extern "C" fn on_fatal_signal(number: libc::c_int) {
    let pid = QEMU_PID.load(Ordering::SeqCst);
    if pid > 0 {
        // SAFETY: kill is async-signal-safe and takes plain integers.
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }
    // SAFETY: raise is async-signal-safe; SA_RESETHAND restored the default action.
    unsafe { libc::raise(number) };
}

fn supervise(running: Running, reader: Reader, writer: Arc<Writer>, signals: SigSet) -> ExitCode {
    let Running {
        mut child,
        _chassis,
        tree,
        tail,
        _sent,
        filesystem,
        console,
        uart,
        stderr,
        log,
        _lock,
    } = running;
    let (events, incoming) = mpsc::channel();

    // Serving starts first: QEMU waits for the vhost-user handshake while it starts up.
    let device_events = events.clone();
    let handler = Arc::new(FuseServer::new(Arc::clone(&tree)));
    std::thread::spawn(move || {
        if let Err(error) = vhost_user::serve(filesystem, handler, DeviceConfig::default()) {
            let _ = device_events.send(Event::DeviceFailed(error));
        }
    });
    for stream in [console, uart] {
        let log = Arc::clone(&log);
        std::thread::spawn(move || console::pump(stream, &log, None));
    }
    let stderr_tail = Arc::clone(&tail);
    std::thread::spawn(move || console::pump(stderr, &log, Some(&stderr_tail)));

    let signal_events = events.clone();
    std::thread::spawn(move || {
        if signals.wait().is_ok() {
            let _ = signal_events.send(Event::Signal);
        }
    });
    // A shared folder on an unresponsive volume can block for a long time; it must not delay
    // reacting to the daemon going away.
    let (shares_sender, shares_receiver) = mpsc::channel();
    let shares_writer = Arc::clone(&writer);
    std::thread::spawn(move || apply_shares(&shares_receiver, &shares_writer, &tree));
    let control_events = events.clone();
    std::thread::spawn(move || read_control(reader, &control_events, &shares_sender));

    // Only this thread calls wait(); stopping goes through the pid, valid until then.
    let exit_events = events;
    std::thread::spawn(move || {
        let status = child.wait();
        QEMU_PID.store(0, Ordering::SeqCst);
        let _ = exit_events.send(Event::QemuExited(status));
    });

    run_events(&incoming, &writer, &tail)
}

fn apply_shares(requests: &Receiver<(u64, Vec<ShareConfig>)>, writer: &Writer, tree: &SharedTree) {
    while let Ok((req, shares)) = requests.recv() {
        let reply = match tree.replace(shares_from(&shares)) {
            Ok(()) => HelperMessage::SharesSet { req },
            Err(error) => HelperMessage::OpFailed {
                req,
                message: error.to_string(),
            },
        };
        // A failed write is noticed by the control reader as the daemon going away.
        let _ = writer.send(&reply);
    }
}

fn read_control(
    mut reader: Reader,
    events: &Sender<Event>,
    shares: &Sender<(u64, Vec<ShareConfig>)>,
) {
    loop {
        let event = match reader.next_message() {
            Ok(Some(DaemonMessage::SetShares { req, shares: list })) => {
                if shares.send((req, list)).is_err() {
                    return;
                }
                continue;
            }
            Ok(Some(DaemonMessage::ForceStop { req })) => Event::ForceStop { req },
            Ok(Some(DaemonMessage::Configure(_))) => {
                Event::DaemonGone(Some(io::Error::other("the daemon configured the VM twice")))
            }
            Ok(None) => Event::DaemonGone(None),
            Err(error) => Event::DaemonGone(Some(error)),
        };
        let is_last = matches!(event, Event::DaemonGone(_));
        if events.send(event).is_err() || is_last {
            return;
        }
    }
}

/// The first event ends the helper's life, whichever it is.
fn run_events(incoming: &Receiver<Event>, writer: &Writer, tail: &Tail) -> ExitCode {
    let Ok(event) = incoming.recv() else {
        stop_qemu();
        return ExitCode::FAILURE;
    };
    match event {
        Event::ForceStop { req } => stop_and_wait(incoming, Some(req), writer),
        Event::DaemonGone(error) => {
            if let Some(error) = error {
                tracing::warn!(%error, "the control channel failed");
            }
            stop_and_wait(incoming, None, writer)
        }
        Event::Signal => stop_and_wait(incoming, None, writer),
        Event::DeviceFailed(error) => {
            tracing::error!(%error, "the shared folder device failed");
            stop_qemu();
            let _ = writer.send(&HelperMessage::StoppedWithError {
                message: format!("the shared folder device failed: {error}"),
            });
            wait_for_exit(incoming)
        }
        Event::QemuExited(status) => {
            let message = exit_message(status, tail);
            let _ = writer.send(&message);
            ExitCode::SUCCESS
        }
    }
}

fn exit_message(status: io::Result<ExitStatus>, tail: &Tail) -> HelperMessage {
    let reason = match status {
        Ok(status) if status.success() => return HelperMessage::GuestStopped,
        Ok(status) => status.to_string(),
        Err(error) => error.to_string(),
    };
    let detail = tail.text();
    let message = if detail.is_empty() {
        format!("QEMU stopped: {reason}")
    } else {
        format!("QEMU stopped: {reason}: {detail}")
    };
    HelperMessage::StoppedWithError { message }
}

/// A hard deadline, so a QEMU stuck in the kernel cannot hold the helper forever.
fn arm_deadline() {
    std::thread::spawn(|| {
        std::thread::sleep(STOP_DEADLINE);
        tracing::error!("QEMU did not stop in time");
        std::process::exit(1);
    });
}

fn stop_and_wait(incoming: &Receiver<Event>, req: Option<u64>, writer: &Writer) -> ExitCode {
    arm_deadline();
    stop_qemu();
    let code = wait_for_exit(incoming);
    if let Some(req) = req {
        let _ = writer.send(&HelperMessage::Stopped { req });
    }
    code
}

fn wait_for_exit(incoming: &Receiver<Event>) -> ExitCode {
    while let Ok(event) = incoming.recv() {
        if matches!(event, Event::QemuExited(_)) {
            return ExitCode::SUCCESS;
        }
    }
    ExitCode::FAILURE
}
