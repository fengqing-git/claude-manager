#![allow(unsafe_code)]

use std::ffi::OsStr;
use std::io;
use std::mem::{size_of, size_of_val, zeroed};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation};
use windows_sys::Win32::Security::SECURITY_CAPABILITIES;
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::Pipes::PeekNamedPipe;
use windows_sys::Win32::System::Threading::*;

use super::arguments::quote;
use super::linux::LinuxPaths;
use super::{
    InstalledRelease, Peer,
    container::{Container, Impersonation},
    files,
    firewall::NetworkLease,
    permissions::Descriptor,
};
use crate::process_context::with_context;
use crate::startup_diagnostics::StartupStage;

pub(super) struct Guest {
    job: OwnedHandle,
    process: OwnedHandle,
    pub(super) pid: u32,
    pub(super) stdout: Option<std::io::PipeReader>,
    pub(super) stderr: Option<std::io::PipeReader>,
    /// What an earlier start with `kernel-irqchip=on` wrote to stderr before it exited.
    pub(super) earlier_stderr: Option<String>,
    _network: NetworkLease,
    _container: Container,
    _paths: LinuxPaths,
    pub(super) stdin: Option<std::io::PipeWriter>,
    _desktop: Option<super::desktop::Desktop>,
}

struct Prepared {
    program: std::path::PathBuf,
    directory: std::path::PathBuf,
    argv: Vec<String>,
    environment: Vec<u16>,
    container: Container,
    network: NetworkLease,
    paths: LinuxPaths,
}

/// An anonymous pipe holds far less than this, so a peek sees everything not yet read.
const STDERR_PEEK: usize = 64 * 1024;

static IRQCHIP_FALLBACK: crate::linux_irqchip_fallback::Fallback =
    crate::linux_irqchip_fallback::Fallback::new();

impl Guest {
    /// Starts QEMU, and once more without `kernel-irqchip=on` if that start fails. What the
    /// failed start wrote to stderr is kept in `earlier_stderr` for the client.
    pub(super) fn start_linux(
        release: &InstalledRelease,
        peer: &Peer,
        request: &crate::linux::Linux,
    ) -> io::Result<Self> {
        let (mut guest, earlier) = crate::linux_irqchip_fallback::start(
            super::linux::kernel_irqchip(),
            &IRQCHIP_FALLBACK,
            |kernel_irqchip| Self::spawn_linux(release, peer, request, kernel_irqchip),
            Self::probe_start,
            super::diagnostics::kernel_irqchip_fallback,
        )?;
        guest.earlier_stderr = earlier;
        Ok(guest)
    }

    /// Waits for the first stdout byte (QEMU's QMP greeting, sent once it is set up), an exit
    /// or ten seconds. Nothing is taken from either pipe: an exit's stderr is only copied, so
    /// the normal relay still delivers it.
    fn probe_start(&mut self) -> crate::linux_irqchip_fallback::Start {
        use crate::linux_irqchip_fallback::Start;
        let ready = |guest: &Self| {
            guest.stdout.as_ref().is_none_or(|stdout| {
                peek(stdout.as_raw_handle(), &mut []).is_ok_and(|(_, available)| available > 0)
            })
        };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            if ready(self) {
                return Start::Running;
            }
            match self.exit_code() {
                Ok(Some(_)) => {
                    if ready(self) {
                        return Start::Running;
                    }
                    let mut text = vec![0; STDERR_PEEK];
                    let copied = self
                        .stderr
                        .as_ref()
                        .and_then(|stderr| peek(stderr.as_raw_handle(), &mut text).ok())
                        .map_or(0, |(copied, _)| copied);
                    return Start::Exited {
                        stderr: crate::linux_irqchip_fallback::tail(&text[..copied], STDERR_PEEK),
                    };
                }
                Ok(None) if std::time::Instant::now() < deadline => {}
                _ => return Start::Running,
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    fn spawn_linux(
        release: &InstalledRelease,
        peer: &Peer,
        request: &crate::linux::Linux,
        kernel_irqchip: bool,
    ) -> io::Result<Self> {
        request.validate().at("validate Linux configuration")?;
        if request.release_id != release.manifest.build_id {
            return Err(invalid("runtime release does not match")).at("match Linux release");
        }
        let assets = release
            .manifest
            .linux
            .as_ref()
            .ok_or_else(|| invalid("signed Linux assets are missing"))
            .at("locate signed Linux assets")?;
        let parent = peer
            .parent
            .as_ref()
            .ok_or_else(|| invalid("missing client identity"))
            .at("identify Linux client")?;
        super::sockets::require_listeners(
            parent.pid,
            [request.ethernet_port, request.management_port],
        )
        .at("verify Linux listeners")?;
        let container =
            Container::prepare(peer, request.account, crate::container::GuestKind::Linux)
                .at("prepare Linux restricted identity")?;
        let paths = LinuxPaths::prepare(peer, &container, request).at("prepare Linux storage")?;
        let program = release.root.join(&assets.qemu);
        let network = NetworkLease::linux(
            &program,
            container.package.pointer(),
            &container.name,
            &[request.ethernet_port, request.management_port],
        )
        .at("prepare Linux WFP filters")?;
        grant_assets(release, &container).at("grant Linux runtime asset access")?;
        let firmware = release
            .launch_path(&assets.firmware_code)
            .at("resolve pinned Linux firmware")?;
        let argv = super::linux::arguments(request, &paths, &firmware, kernel_irqchip)
            .at("build Linux process arguments")?;
        Self::start(
            peer,
            Prepared {
                program,
                directory: release.root.clone(),
                argv,
                environment: super::linux::environment(&paths.directory)
                    .at("build Linux process environment")?,
                container,
                network,
                paths,
            },
        )
        .at("create isolated Linux process")
    }

    fn start(peer: &Peer, prepared: Prepared) -> io::Result<Self> {
        let Prepared {
            program,
            directory,
            argv,
            environment,
            container,
            network,
            paths,
        } = prepared;
        if container.restricted.is_none() {
            return Err(invalid("missing restricted guest identity"));
        }
        let desktop = container
            .restricted
            .as_ref()
            .map(|identity| super::desktop::Desktop::new(&identity.logon))
            .transpose()
            .at("create private Linux desktop")?;
        let line = std::iter::once(program.as_os_str().to_string_lossy().into_owned())
            .chain(argv)
            .map(|v| quote(&v))
            .collect::<Vec<_>>()
            .join(" ");
        let mut line = files::wide(OsStr::new(&line)).at("encode process command line")?;
        let program = files::wide(program.as_os_str()).at("encode process executable")?;
        let directory = files::wide(directory.as_os_str()).at("encode process directory")?;
        let (stdout, stdout_child) = std::io::pipe().at("create process stdout pipe")?;
        let (stderr, stderr_child) = std::io::pipe().at("create process stderr pipe")?;
        let (stdin_child, stdin) = std::io::pipe().at("create process stdin pipe")?;
        let inherited = [
            stdin_child.as_raw_handle(),
            stdout_child.as_raw_handle(),
            stderr_child.as_raw_handle(),
        ];
        for handle in inherited {
            // SAFETY: only these temporary child ends are marked inheritable; HANDLE_LIST scopes them.
            if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) }
                == 0
            {
                return Err(io::Error::last_os_error()).at("mark child pipe inheritable");
            }
        }
        let mut capabilities = container.capabilities();
        let security = SECURITY_CAPABILITIES {
            AppContainerSid: container.package.pointer(),
            Capabilities: capabilities.as_mut_ptr(),
            CapabilityCount: capabilities.len() as u32,
            Reserved: 0,
        };
        let attributes = Attributes::new(desktop.is_none().then_some(&security), &inherited)
            .at("prepare process attributes")?;
        let process_descriptor = container
            .restricted
            .as_ref()
            .map(|identity| {
                identity
                    .policy
                    .private_object_sddl()
                    .and_then(|sddl| Descriptor::parse(&sddl))
            })
            .transpose()
            .at("prepare Linux process access")?;
        let thread_descriptor = container
            .restricted
            .as_ref()
            .map(|identity| {
                identity
                    .policy
                    .private_object_sddl()
                    .and_then(|sddl| Descriptor::parse(&sddl))
            })
            .transpose()
            .at("prepare Linux thread access")?;
        let process_security = process_descriptor.as_ref().map(Descriptor::attributes);
        let thread_security = thread_descriptor.as_ref().map(Descriptor::attributes);
        // SAFETY: zeroed STARTUPINFOEXW is initialized below before use.
        let mut startup: STARTUPINFOEXW = unsafe { zeroed() };
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = inherited[0];
        startup.StartupInfo.hStdOutput = inherited[1];
        startup.StartupInfo.hStdError = inherited[2];
        startup.StartupInfo.lpDesktop = desktop.as_ref().map_or(null_mut(), |value| value.name());
        startup.lpAttributeList = attributes.pointer();
        let mut information = PROCESS_INFORMATION::default();
        let mut create = || {
            // SAFETY: the authenticated restricted user token, exact signed executable,
            // environment and explicit handle/security lists remain live for this call.
            if unsafe {
                CreateProcessAsUserW(
                    container.token.as_raw_handle(),
                    program.as_ptr(),
                    line.as_mut_ptr(),
                    process_security.as_ref().map_or(null(), std::ptr::from_ref),
                    thread_security.as_ref().map_or(null(), std::ptr::from_ref),
                    1,
                    CREATE_SUSPENDED
                        | EXTENDED_STARTUPINFO_PRESENT
                        | CREATE_UNICODE_ENVIRONMENT
                        | CREATE_NO_WINDOW,
                    environment.as_ptr().cast(),
                    directory.as_ptr(),
                    &startup.StartupInfo,
                    &mut information,
                )
            } == 0
            {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        };
        super::desktop::with_stable_station(|| {
            if desktop.is_some() {
                create()
            } else {
                with_context(|| Impersonation::new(peer.token.as_raw_handle()), create)
            }
        })?;
        // SAFETY: successful creation transferred both handles.
        let mut pending = Pending {
            process: unsafe { OwnedHandle::from_raw_handle(information.hProcess) },
            thread: unsafe { OwnedHandle::from_raw_handle(information.hThread) },
            resumed: false,
        };
        let job = job(desktop.is_some()).at("create containment job")?;
        // SAFETY: both handles are owned; the suspended child cannot execute before assignment.
        if unsafe { AssignProcessToJobObject(job.as_raw_handle(), pending.process.as_raw_handle()) }
            == 0
        {
            return Err(io::Error::last_os_error()).at("assign suspended process to job");
        }
        super::token::verify(pending.process.as_raw_handle(), peer, &container)
            .at("verify suspended process token")?;
        // Before its first instruction; a guest Windows may throttle still starts.
        if let Err(error) = super::full_speed::apply(pending.process.as_raw_handle()) {
            super::diagnostics::full_speed_failure(&error);
        }
        // SAFETY: all isolation and identity checks completed before releasing the sole initial thread.
        if unsafe { ResumeThread(pending.thread.as_raw_handle()) } == u32::MAX {
            return Err(io::Error::last_os_error()).at("ResumeThread isolated process");
        }
        pending.resumed = true;
        let process = pending
            .process
            .try_clone()
            .at("retain resumed process handle")?;
        drop((pending, stdout_child, stderr_child, stdin_child));
        Ok(Self {
            job,
            process,
            pid: information.dwProcessId,
            stdout: Some(stdout),
            stderr: Some(stderr),
            earlier_stderr: None,
            _network: network,
            _container: container,
            _paths: paths,
            stdin: Some(stdin),
            _desktop: desktop,
        })
    }

    pub(super) fn exit_code(&self) -> io::Result<Option<u32>> {
        let mut code = 0;
        // SAFETY: the process handle remains owned during the query.
        if unsafe { GetExitCodeProcess(self.process.as_raw_handle(), &mut code) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((code != 259).then_some(code))
    }
    pub(super) fn stop(&self) {
        // SAFETY: this private kill-on-close job contains only this admitted guest tree.
        unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) };
    }
}

impl Drop for Guest {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Pending {
    process: OwnedHandle,
    thread: OwnedHandle,
    resumed: bool,
}
impl Drop for Pending {
    fn drop(&mut self) {
        if !self.resumed {
            // SAFETY: the handle pins only the newly created suspended child.
            unsafe { TerminateProcess(self.process.as_raw_handle(), 1) };
        }
    }
}

fn job(linux: bool) -> io::Result<OwnedHandle> {
    // SAFETY: a null name creates a private unnamed job with a non-inheritable handle.
    let handle = unsafe { CreateJobObjectW(null(), null()) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: successful creation transferred this job handle.
    let job = unsafe { OwnedHandle::from_raw_handle(handle) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
        | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
    limits.BasicLimitInformation.ActiveProcessLimit = if linux { 1 } else { 16 };
    // SAFETY: the sized limits structure is live and belongs to this new job.
    if unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(job)
}

struct Attributes(Vec<usize>);
impl Attributes {
    fn new(security: Option<&SECURITY_CAPABILITIES>, handles: &[HANDLE]) -> io::Result<Self> {
        let count = if security.is_some() { 2 } else { 1 };
        let mut size = 0;
        // SAFETY: documented size query does not access a null list.
        unsafe { InitializeProcThreadAttributeList(null_mut(), count, 0, &mut size) };
        if size == 0 || size > 65536 {
            return Err(invalid("invalid startup attribute size"));
        }
        let mut storage = vec![0usize; size.div_ceil(size_of::<usize>())];
        // SAFETY: allocated aligned storage has the queried size.
        if unsafe {
            InitializeProcThreadAttributeList(storage.as_mut_ptr().cast(), count, 0, &mut size)
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let value = Self(storage);
        if let Some(security) = security {
            // SAFETY: the capabilities remain live through process creation.
            if unsafe {
                UpdateProcThreadAttribute(
                    value.pointer(),
                    0,
                    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES as usize,
                    (security as *const SECURITY_CAPABILITIES).cast(),
                    size_of::<SECURITY_CAPABILITIES>(),
                    null_mut(),
                    null(),
                )
            } == 0
            {
                return Err(io::Error::last_os_error());
            }
        }
        // SAFETY: only these explicit pipe handles may be inherited.
        if unsafe {
            UpdateProcThreadAttribute(
                value.pointer(),
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                handles.as_ptr().cast(),
                size_of_val(handles),
                null_mut(),
                null(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(value)
    }
    fn pointer(&self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.0.as_ptr().cast_mut().cast()
    }
}
impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: this owner is constructed only after successful initialization.
        unsafe { DeleteProcThreadAttributeList(self.pointer()) };
    }
}

/// Copies what an anonymous pipe holds into `buffer` without taking it: the bytes copied and
/// the bytes waiting.
fn peek(pipe: HANDLE, buffer: &mut [u8]) -> io::Result<(usize, u32)> {
    let (mut copied, mut waiting) = (0, 0);
    // SAFETY: the buffer is as long as the size given; both outputs stay live.
    let peeked = unsafe {
        PeekNamedPipe(
            pipe,
            if buffer.is_empty() {
                null_mut()
            } else {
                buffer.as_mut_ptr().cast()
            },
            buffer.len() as u32,
            &mut copied,
            &mut waiting,
            null_mut(),
        )
    };
    if peeked == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((copied as usize, waiting))
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}

fn grant_assets(release: &InstalledRelease, container: &Container) -> io::Result<()> {
    let mut directories = std::collections::HashSet::from([release.root.clone()]);
    for member in &release.manifest.files {
        if !matches!(
            member.role,
            crate::manifest::Role::Library
                | crate::manifest::Role::LinuxQemu
                | crate::manifest::Role::LinuxFirmware
        ) {
            continue;
        }
        let path = release.root.join(&member.path);
        let file =
            super::permissions::writable_handle(&path, false).at("open signed runtime file ACL")?;
        super::permissions::grant(&file, container.assets.pointer(), 0x0012_00a9, false, None)
            .at("grant signed runtime file capability")?;
        let mut parent = path.parent();
        while let Some(path) = parent {
            if !path.starts_with(&release.root) {
                break;
            }
            directories.insert(path.to_path_buf());
            parent = path.parent();
        }
    }
    for directory in directories {
        let file = super::permissions::writable_handle(&directory, true)
            .at("open signed runtime directory ACL")?;
        super::permissions::grant(&file, container.assets.pointer(), 0x0012_00a9, false, None)
            .at("grant signed runtime directory capability")?;
    }
    Ok(())
}
