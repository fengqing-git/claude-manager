#![allow(unsafe_code)]

use std::ffi::{CString, OsString};
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr;

use super::BrowserChild;

pub struct BrowserSpawn<'a> {
    pub program: &'a Path,
    pub arguments: &'a [OsString],
    pub environment: &'a [(OsString, OsString)],
    pub directory: Option<&'a Path>,
    pub descriptors: &'a [(BorrowedFd<'a>, RawFd)],
    pub process_group: Option<u32>,
    pub disclaim_responsibility: bool,
    pub cpu_mitigations: bool,
}

#[allow(clippy::disallowed_methods)] // Explicit descriptor map and CLOEXEC_DEFAULT are required here.
pub fn spawn_browser_child(spec: &BrowserSpawn<'_>) -> io::Result<BrowserChild> {
    if !spec.program.is_absolute()
        || spec.descriptors.len() > 64
        || spec.arguments.len() > 256
        || spec.environment.len() > 128
        || spec
            .arguments
            .iter()
            .map(|value| value.len())
            .sum::<usize>()
            > 65536
        || spec
            .environment
            .iter()
            .map(|(name, value)| name.len() + value.len())
            .sum::<usize>()
            > 65536
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid browser spawn",
        ));
    }
    let mut targets = std::collections::HashSet::new();
    for (_, target) in spec.descriptors {
        if !(0..=16384).contains(target) || !targets.insert(*target) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid browser descriptor map",
            ));
        }
    }
    let program = cstring(spec.program.as_os_str())?;
    let arguments: Vec<_> = std::iter::once(spec.program.as_os_str())
        .chain(spec.arguments.iter().map(OsString::as_os_str))
        .map(cstring)
        .collect::<io::Result<_>>()?;
    let environment: Vec<_> = spec
        .environment
        .iter()
        .map(|(name, value)| {
            if name.is_empty() || name.as_bytes().contains(&b'=') {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid browser environment",
                ));
            }
            let mut variable = name.clone();
            variable.push("=");
            variable.push(value);
            cstring(&variable)
        })
        .collect::<io::Result<_>>()?;
    let mut argv: Vec<_> = arguments
        .iter()
        .map(|value| value.as_ptr().cast_mut())
        .collect();
    argv.push(ptr::null_mut());
    let mut envp: Vec<_> = environment
        .iter()
        .map(|value| value.as_ptr().cast_mut())
        .collect();
    envp.push(ptr::null_mut());
    let mut attributes = Attributes::new()?;
    super::attributes::configure(
        &mut attributes.0,
        spec.disclaim_responsibility,
        spec.cpu_mitigations,
    )?;
    let mut flags = libc::POSIX_SPAWN_CLOEXEC_DEFAULT
        | libc::POSIX_SPAWN_SETSIGMASK
        | libc::POSIX_SPAWN_SETSIGDEF;
    if let Some(group) = spec.process_group {
        let group = i32::try_from(group).map_err(io::Error::other)?;
        // SAFETY: attributes is initialized and the group is a checked pid_t.
        check(unsafe { libc::posix_spawnattr_setpgroup(&mut attributes.0, group) })?;
        flags |= libc::POSIX_SPAWN_SETPGROUP;
    }
    // SAFETY: signal sets are fully initialized before being passed to the spawn API.
    unsafe {
        let mut mask: libc::sigset_t = std::mem::zeroed();
        let mut defaults: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut mask);
        libc::sigemptyset(&mut defaults);
        for signal in [libc::SIGPIPE, libc::SIGINT, libc::SIGTERM, libc::SIGCHLD] {
            libc::sigaddset(&mut defaults, signal);
        }
        check(libc::posix_spawnattr_setsigmask(&mut attributes.0, &mask))?;
        check(libc::posix_spawnattr_setsigdefault(
            &mut attributes.0,
            &defaults,
        ))?;
        check(libc::posix_spawnattr_setflags(
            &mut attributes.0,
            i16::try_from(flags).map_err(io::Error::other)?,
        ))?;
    }
    let mut actions = Actions::new()?;
    // SAFETY: actions is initialized; the path is a static NUL-terminated string.
    unsafe {
        for (descriptor, mode) in [
            (0, libc::O_RDONLY),
            (1, libc::O_WRONLY),
            (2, libc::O_WRONLY),
        ] {
            check(libc::posix_spawn_file_actions_addopen(
                &mut actions.0,
                descriptor,
                c"/dev/null".as_ptr(),
                mode,
                0,
            ))?;
        }
    }
    let floor = targets.iter().copied().max().unwrap_or(2).max(64) + 1;
    let mut copies = Vec::new();
    for (source, target) in spec.descriptors {
        // SAFETY: source is borrowed for the duration of spawn. fcntl creates a new descriptor.
        let copy = unsafe { libc::fcntl(source.as_raw_fd(), libc::F_DUPFD_CLOEXEC, floor) };
        if copy < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: copy is a new descriptor owned exclusively by this vector.
        copies.push(unsafe { OwnedFd::from_raw_fd(copy) });
        // SAFETY: actions is initialized and both descriptor numbers are checked.
        check(unsafe { libc::posix_spawn_file_actions_adddup2(&mut actions.0, copy, *target) })?;
    }
    let directory = spec.directory.map(PathBuf::from);
    let directory = directory
        .as_deref()
        .map(|path| cstring(path.as_os_str()))
        .transpose()?;
    if let Some(directory) = &directory {
        // SAFETY: actions and directory remain alive throughout posix_spawn.
        check(unsafe {
            libc::posix_spawn_file_actions_addchdir_np(&mut actions.0, directory.as_ptr())
        })?;
    }
    let mut pid = 0;
    // SAFETY: all pointer arrays and spawn objects remain valid until this call returns.
    check(unsafe {
        libc::posix_spawn(
            &mut pid,
            program.as_ptr(),
            &actions.0,
            &attributes.0,
            argv.as_ptr(),
            envp.as_ptr(),
        )
    })?;
    Ok(BrowserChild::new(pid))
}

fn cstring(value: &std::ffi::OsStr) -> io::Result<CString> {
    CString::new(value.as_bytes()).map_err(io::Error::other)
}
fn check(value: i32) -> io::Result<()> {
    if value == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(value))
    }
}

struct Attributes(libc::posix_spawnattr_t);
impl Attributes {
    fn new() -> io::Result<Self> {
        let mut value = MaybeUninit::uninit();
        // SAFETY: the spawn API initializes the object on success.
        check(unsafe { libc::posix_spawnattr_init(value.as_mut_ptr()) })?;
        // SAFETY: the successful initializer wrote the complete object.
        Ok(Self(unsafe { value.assume_init() }))
    }
}
impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: this object was initialized once.
        unsafe {
            libc::posix_spawnattr_destroy(&mut self.0);
        }
    }
}

struct Actions(libc::posix_spawn_file_actions_t);
impl Actions {
    fn new() -> io::Result<Self> {
        let mut value = MaybeUninit::uninit();
        // SAFETY: the spawn API initializes the object on success.
        check(unsafe { libc::posix_spawn_file_actions_init(value.as_mut_ptr()) })?;
        // SAFETY: the successful initializer wrote the complete object.
        Ok(Self(unsafe { value.assume_init() }))
    }
}
impl Drop for Actions {
    fn drop(&mut self) {
        // SAFETY: this object was initialized once.
        unsafe {
            libc::posix_spawn_file_actions_destroy(&mut self.0);
        }
    }
}
