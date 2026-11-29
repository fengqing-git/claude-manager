//! The QEMU command line and starting it: VM files and channels arrive as inherited
//! descriptors; the helper's private SMBIOS table has its own literal read grant.
#![allow(unsafe_code)]

use std::ffi::CString;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use cm_vmhelper::protocol::ConfigureRequest;
use nix::fcntl::{FcntlArg, FdFlag, fcntl};
use nix::sys::signal::{SigSet, SigmaskHow, sigprocmask};

use crate::sandbox;

mod chassis;
pub(crate) use chassis::Table as ChassisTable;
mod devices;
mod hardware;
#[cfg(test)]
mod presentation_tests;
use hardware::{valid_disk_serial, valid_smbios};

const QUEUE_SIZE: u16 = 1024;
/// Free page reporting only: nothing ever inflates the balloon (docs/vm.md).
const BALLOON: &str = "virtio-balloon-pci,free-page-reporting=on";

/// The descriptor numbers QEMU's arguments name.
#[derive(Debug, Clone, Copy)]
struct Numbers<'a> {
    firmware: RawFd,
    variables: RawFd,
    variables_read: RawFd,
    root: RawFd,
    root_read: RawFd,
    seed: RawFd,
    chassis: Option<&'a Path>,
    ethernet: RawFd,
    management: RawFd,
    qmp: RawFd,
    filesystem: RawFd,
    console: RawFd,
    uart: RawFd,
}

fn arguments(request: &ConfigureRequest, numbers: Numbers<'_>) -> io::Result<Vec<String>> {
    if request.cpus == 0 || request.cpus > 64 || !(256..=1_048_576).contains(&request.memory_mib) {
        return Err(invalid("invalid CPU or memory allocation"));
    }
    if request.instance_id.is_empty()
        || !request
            .instance_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        return Err(invalid("invalid instance id"));
    }
    let is_mac = request.mac.len() == 17
        && request
            .mac
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b':');
    if !is_mac {
        return Err(invalid("invalid MAC address"));
    }
    if !valid_smbios(&request.smbios) {
        return Err(invalid("invalid SMBIOS values"));
    }
    if chassis::table(request)?.is_some() != numbers.chassis.is_some() {
        return Err(invalid("missing or unexpected chassis descriptor"));
    }
    if request
        .disk_serial
        .as_deref()
        .is_some_and(|serial| !valid_disk_serial(serial))
    {
        return Err(invalid("invalid root disk serial"));
    }
    if !devices::valid(
        request.presentation.as_ref(),
        request.disk_identity.as_ref(),
        request.disk_serial.as_deref(),
        cm_model::HardwareArch::Aarch64,
    ) {
        return Err(invalid("invalid hardware presentation"));
    }
    let Numbers {
        firmware,
        variables,
        variables_read,
        root,
        root_read,
        seed,
        chassis,
        ethernet,
        management,
        qmp,
        filesystem,
        console,
        uart,
    } = numbers;
    let memory = request.memory_mib;
    let cpu = request
        .presentation
        .as_ref()
        .and_then(|hardware| hardware.arm_cpu)
        .map_or_else(
            || "host".to_owned(),
            |model| format!("host,midr={:#x}", model.midr()),
        );
    let mut result: Vec<String> = [
        "-no-user-config",
        "-nodefaults",
        "-no-reboot",
        "-S",
        "-display",
        "none",
        "-monitor",
        "none",
        "-machine",
        "virt,memory-backend=cm-ram",
        "-accel",
        "hvf",
        "-cpu",
        cpu.as_str(),
        // The firmware otherwise waits seconds for a key nobody can press.
        "-boot",
        "menu=on,splash-time=0",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    let mut add = |key: &str, value: String| {
        result.push(key.to_owned());
        result.push(value);
    };
    add("-name", format!("guest={}", request.instance_id));
    add("-smp", request.cpus.to_string());
    add("-m", format!("{memory}M"));
    // vhost-user needs guest memory it can map: the shared-memory backend hands it over.
    add(
        "-object",
        format!("memory-backend-shm,id=cm-ram,size={memory}M"),
    );
    add("-add-fd", format!("fd={firmware},set=1,opaque=firmware"));
    add("-add-fd", format!("fd={variables},set=2,opaque=variables"));
    add(
        "-add-fd",
        format!("fd={variables_read},set=2,opaque=variables-read"),
    );
    add("-add-fd", format!("fd={root},set=3,opaque=root"));
    add("-add-fd", format!("fd={root_read},set=3,opaque=root-read"));
    add("-add-fd", format!("fd={seed},set=4,opaque=seed"));
    add(
        "-drive",
        "if=pflash,unit=0,format=raw,readonly=on,file=/dev/fdset/1".into(),
    );
    add(
        "-drive",
        "if=pflash,unit=1,format=raw,file=/dev/fdset/2".into(),
    );
    add(
        "-drive",
        "if=none,id=root,format=raw,cache=writeback,file=/dev/fdset/3".into(),
    );
    for device in devices::root(
        request.presentation.as_ref(),
        request.disk_serial.as_deref(),
        request.disk_identity.as_ref(),
    )? {
        add("-device", device);
    }
    add(
        "-drive",
        "if=none,id=seed,format=raw,readonly=on,file=/dev/fdset/4".into(),
    );
    add("-device", "virtio-blk-pci,drive=seed".into());
    add("-device", "virtio-rng-pci".into());
    add(
        "-netdev",
        format!("stream,id=managed,server=off,addr.type=fd,addr.str={ethernet}"),
    );
    add(
        "-device",
        devices::nic(request.presentation.as_ref(), &request.mac),
    );
    add(
        "-device",
        devices::gpu(request.presentation.as_ref()).into(),
    );
    add(
        "-device",
        devices::usb(request.presentation.as_ref()).into(),
    );
    add("-device", "usb-kbd,bus=xhci.0".into());
    add("-device", "usb-tablet,bus=xhci.0".into());
    add("-device", "virtio-serial-pci".into());
    add("-chardev", format!("socket,id=cm-console,fd={console}"));
    add("-device", "virtconsole,chardev=cm-console".into());
    add("-chardev", format!("socket,id=management,fd={management}"));
    add(
        "-device",
        "virtserialport,chardev=management,name=org.claude-manager.management".into(),
    );
    for value in &request.smbios {
        if chassis.is_some() && value.starts_with("type=3,") {
            continue;
        }
        add("-smbios", value.clone());
    }
    if let Some(path) = chassis {
        let path = path
            .to_str()
            .filter(|path| !path.chars().any(char::is_control))
            .ok_or_else(|| invalid("invalid private chassis path"))?;
        add("-smbios", format!("file={}", path.replace(',', ",,")));
    }
    add("-chardev", format!("socket,id=cm-uart,fd={uart}"));
    add("-serial", "chardev:cm-uart".into());
    add("-chardev", format!("socket,id=filesystem,fd={filesystem}"));
    add(
        "-device",
        format!("vhost-user-fs-pci,chardev=filesystem,tag=cm,queue-size={QUEUE_SIZE}"),
    );
    // Last, so existing VMs keep every PCI slot. Hands memory Linux frees back to macOS.
    add("-device", BALLOON.into());
    add("-chardev", format!("socket,id=qmp,fd={qmp}"));
    add("-object", "monitor-qmp,id=cm-qmp,chardev=qmp".into());
    Ok(result)
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

/// The helper's and daemon's ends of the channels QEMU was given.
pub(crate) struct Started {
    pub child: Child,
    pub ethernet: OwnedFd,
    pub management: OwnedFd,
    pub qmp: OwnedFd,
    pub filesystem: UnixStream,
    pub console: UnixStream,
    pub uart: UnixStream,
    pub stderr: std::process::ChildStderr,
    pub chassis: Option<ChassisTable>,
}

/// Opens everything and starts QEMU paused. Must run before the helper starts any thread (see
/// [`sandbox::apply`]). `lock` is inherited so it stays held for as long as QEMU runs.
pub(crate) fn start(request: &ConfigureRequest, lock: OwnedFd) -> io::Result<Started> {
    let qemu = std::fs::canonicalize(&request.qemu)?;
    let firmware = open_read(Path::new(&request.firmware))?;
    let variables = open_write(Path::new(&request.uefi_vars))?;
    let variables_read = open_read(Path::new(&request.uefi_vars))?;
    let root = open_write(Path::new(&request.root_disk))?;
    let root_read = open_read(Path::new(&request.root_disk))?;
    let seed = open_read(Path::new(&request.seed_disk))?;
    let chassis = chassis::prepare(request)?;
    let (ethernet, ethernet_qemu) = UnixStream::pair()?;
    let (management, management_qemu) = UnixStream::pair()?;
    let (qmp, qmp_qemu) = UnixStream::pair()?;
    let (filesystem, filesystem_qemu) = UnixStream::pair()?;
    let (console, console_qemu) = UnixStream::pair()?;
    let (uart, uart_qemu) = UnixStream::pair()?;
    let args = arguments(
        request,
        Numbers {
            firmware: firmware.as_raw_fd(),
            variables: variables.as_raw_fd(),
            variables_read: variables_read.as_raw_fd(),
            root: root.as_raw_fd(),
            root_read: root_read.as_raw_fd(),
            seed: seed.as_raw_fd(),
            chassis: chassis.as_ref().map(ChassisTable::path),
            ethernet: ethernet_qemu.as_raw_fd(),
            management: management_qemu.as_raw_fd(),
            qmp: qmp_qemu.as_raw_fd(),
            filesystem: filesystem_qemu.as_raw_fd(),
            console: console_qemu.as_raw_fd(),
            uart: uart_qemu.as_raw_fd(),
        },
    )?;
    let inherited: Vec<RawFd> = [
        firmware.as_raw_fd(),
        variables.as_raw_fd(),
        variables_read.as_raw_fd(),
        root.as_raw_fd(),
        root_read.as_raw_fd(),
        seed.as_raw_fd(),
        ethernet_qemu.as_raw_fd(),
        management_qemu.as_raw_fd(),
        qmp_qemu.as_raw_fd(),
        filesystem_qemu.as_raw_fd(),
        console_qemu.as_raw_fd(),
        uart_qemu.as_raw_fd(),
        lock.as_raw_fd(),
    ]
    .into();
    let profile: CString = sandbox::profile_for(&qemu, chassis.as_ref())?;
    let mut command = Command::new(&qemu);
    command
        .args(&args)
        .env_clear()
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    // SAFETY: the helper is single-threaded here, so this is sound between fork and exec.
    unsafe {
        command.pre_exec(move || {
            for descriptor in &inherited {
                let borrowed = std::os::fd::BorrowedFd::borrow_raw(*descriptor);
                fcntl(borrowed, FcntlArg::F_SETFD(FdFlag::empty()))?;
            }
            sigprocmask(SigmaskHow::SIG_SETMASK, Some(&SigSet::empty()), None)?;
            sandbox::apply(&profile)
        });
    }
    let mut child = command.spawn()?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| io::Error::other("QEMU has no stderr pipe"))?;
    Ok(Started {
        child,
        ethernet: ethernet.into(),
        management: management.into(),
        qmp: qmp.into(),
        filesystem,
        console,
        uart,
        stderr,
        chassis,
    })
}

fn open_read(path: &Path) -> io::Result<File> {
    regular(
        OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(path)?,
    )
}

fn open_write(path: &Path) -> io::Result<File> {
    regular(
        OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(path)?,
    )
}

fn regular(file: File) -> io::Result<File> {
    if file.metadata()?.is_file() {
        Ok(file)
    } else {
        Err(invalid("a VM file is not a regular file"))
    }
}

#[cfg(test)]
mod tests;
