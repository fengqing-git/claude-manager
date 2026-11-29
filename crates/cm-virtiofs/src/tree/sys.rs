//! Safe wrappers over the macOS calls that `nix` does not offer.

use std::ffi::CStr;
use std::os::fd::{AsRawFd, BorrowedFd};

use nix::errno::Errno;
use nix::sys::resource::{Resource, getrlimit, setrlimit};

use super::fd_budget;

pub(super) fn get_xattr(
    fd: BorrowedFd<'_>,
    name: &CStr,
    out: Option<&mut [u8]>,
) -> Result<usize, Errno> {
    let (pointer, capacity) = match out {
        Some(buffer) => (buffer.as_mut_ptr().cast(), buffer.len()),
        None => (std::ptr::null_mut(), 0),
    };
    // SAFETY: `name` is NUL-terminated; `pointer` is either null with capacity 0 (a size query)
    // or valid for `capacity` writable bytes for the duration of the call.
    let read = unsafe { libc::fgetxattr(fd.as_raw_fd(), name.as_ptr(), pointer, capacity, 0, 0) };
    Errno::result(read).map(|read| read as usize)
}

pub(super) fn set_xattr(
    fd: BorrowedFd<'_>,
    name: &CStr,
    value: &[u8],
    flags: i32,
) -> Result<(), Errno> {
    // SAFETY: `name` is NUL-terminated and `value` is valid for `value.len()` readable bytes.
    let result = unsafe {
        libc::fsetxattr(
            fd.as_raw_fd(),
            name.as_ptr(),
            value.as_ptr().cast(),
            value.len(),
            0,
            flags,
        )
    };
    Errno::result(result).map(drop)
}

pub(super) fn remove_xattr(fd: BorrowedFd<'_>, name: &CStr) -> Result<(), Errno> {
    // SAFETY: `name` is NUL-terminated.
    let result = unsafe { libc::fremovexattr(fd.as_raw_fd(), name.as_ptr(), 0) };
    Errno::result(result).map(drop)
}

pub(super) fn list_xattr(fd: BorrowedFd<'_>, out: Option<&mut [u8]>) -> Result<usize, Errno> {
    let (pointer, capacity) = match out {
        Some(buffer) => (buffer.as_mut_ptr().cast(), buffer.len()),
        None => (std::ptr::null_mut(), 0),
    };
    // SAFETY: `pointer` is either null with capacity 0 (a size query) or valid for `capacity`
    // writable bytes for the duration of the call.
    let read = unsafe { libc::flistxattr(fd.as_raw_fd(), pointer, capacity, 0) };
    Errno::result(read).map(|read| read as usize)
}

pub(super) fn rename_with_flags(
    old_directory: BorrowedFd<'_>,
    old_name: &CStr,
    new_directory: BorrowedFd<'_>,
    new_name: &CStr,
    flags: libc::c_uint,
) -> Result<(), Errno> {
    // SAFETY: both names are NUL-terminated and both directory fds are borrowed for the call.
    let result = unsafe {
        libc::renameatx_np(
            old_directory.as_raw_fd(),
            old_name.as_ptr(),
            new_directory.as_raw_fd(),
            new_name.as_ptr(),
            flags,
        )
    };
    Errno::result(result).map(drop)
}

pub(super) fn make_fifo(
    directory: BorrowedFd<'_>,
    name: &CStr,
    mode: libc::mode_t,
) -> Result<(), Errno> {
    // SAFETY: `name` is NUL-terminated and the directory fd is borrowed for the call.
    let result = unsafe { libc::mkfifoat(directory.as_raw_fd(), name.as_ptr(), mode) };
    Errno::result(result).map(drop)
}

unsafe extern "C" {
    // Sets this thread's own working directory; -1 returns to the process's. macOS has no
    // bindat, and QEMU's 9p server creates its special files the same way.
    fn pthread_fchdir_np(directory: libc::c_int) -> libc::c_int;
}

/// Creates a socket node by binding, the only way macOS makes one, then closes the socket. The
/// node stays: Linux connects to its own socket inside the guest and never reaches this one.
pub(super) fn make_socket_node(
    directory: BorrowedFd<'_>,
    name: &CStr,
    mode: libc::mode_t,
) -> Result<(), Errno> {
    let bytes = name.to_bytes();
    // SAFETY: sockaddr_un is plain data, for which all zeroes is a valid value.
    let mut address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    if bytes.len() >= address.sun_path.len() {
        return Err(Errno::ENAMETOOLONG);
    }
    for (slot, byte) in address.sun_path.iter_mut().zip(bytes) {
        *slot = *byte as libc::c_char;
    }
    address.sun_family = libc::AF_UNIX as libc::sa_family_t;
    let length = std::mem::size_of::<libc::sockaddr_un>();
    address.sun_len = length as u8;
    // SAFETY: plain integers; the result is checked before it is used.
    let socket = Errno::result(unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_STREAM, 0) })?;
    // SAFETY: `socket` was just created here, so this is its only owner.
    let socket = unsafe { <std::os::fd::OwnedFd as std::os::fd::FromRawFd>::from_raw_fd(socket) };
    // SAFETY: the directory fd is borrowed for the call; only this thread is affected.
    Errno::result(unsafe { pthread_fchdir_np(directory.as_raw_fd()) })?;
    // SAFETY: `address` is a valid sockaddr_un of `length` bytes, and the socket is open. The
    // name is one verified component, resolved against this thread's directory.
    let bound = unsafe {
        libc::bind(
            socket.as_raw_fd(),
            (&raw const address).cast(),
            length as libc::socklen_t,
        )
    };
    // Read before the next call can overwrite errno.
    let bound = Errno::result(bound);
    // SAFETY: -1 is the documented way back; this cannot fail for a live thread.
    unsafe { pthread_fchdir_np(-1) };
    bound?;
    // SAFETY: `name` is NUL-terminated and the directory fd is borrowed for the call.
    let changed = unsafe {
        libc::fchmodat(
            directory.as_raw_fd(),
            name.as_ptr(),
            mode,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    Errno::result(changed).map(drop)
}

/// Asks for `length` more bytes past the current physical end of the file.
pub(super) fn preallocate(fd: BorrowedFd<'_>, length: i64) -> Result<(), Errno> {
    let mut request = libc::fstore_t {
        fst_flags: libc::F_ALLOCATEALL,
        fst_posmode: libc::F_PEOFPOSMODE,
        fst_offset: 0,
        fst_length: length,
        fst_bytesalloc: 0,
    };
    // SAFETY: F_PREALLOCATE reads and updates the `fstore_t` passed by pointer, which lives
    // for the duration of the call.
    let result = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_PREALLOCATE, &raw mut request) };
    Errno::result(result).map(drop)
}

/// Sets RLIMIT_NOFILE, soft and hard, to `budget` or the hard limit if that is lower, and
/// returns the soft limit now in effect. The hard limit stays lowered for the life of the
/// process and of every process it starts after this.
pub(super) fn cap_fd_limit(budget: u64) -> u64 {
    let (soft, hard) = match getrlimit(Resource::RLIMIT_NOFILE) {
        Ok(limits) => limits,
        Err(error) => {
            tracing::warn!(%error, "cannot read the open file limit");
            return budget.min(256);
        }
    };
    let target = budget.min(hard);
    match setrlimit(Resource::RLIMIT_NOFILE, target, target) {
        Ok(()) => target,
        Err(error) => {
            tracing::warn!(%error, soft, hard, target, "cannot cap the open file limit");
            soft.min(target)
        }
    }
}

/// `kern.maxfiles` and `kern.maxfilesperproc`.
pub(super) fn file_table() -> (u64, u64) {
    (
        sysctl_int(c"kern.maxfiles").unwrap_or(fd_budget::FALLBACK_MAX_FILES),
        sysctl_int(c"kern.maxfilesperproc").unwrap_or(fd_budget::FALLBACK_MAX_PER_PROCESS),
    )
}

fn sysctl_int(name: &CStr) -> Option<u64> {
    let mut value: libc::c_int = 0;
    let mut size = size_of::<libc::c_int>();
    // SAFETY: the name is NUL-terminated, `value` and `size` are valid out-pointers matching the
    // size passed, and no new value is being set.
    let result = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            (&raw mut value).cast(),
            &raw mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (result == 0 && value > 0).then_some(value as u64)
}
