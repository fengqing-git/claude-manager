//! Platform calls that need `unsafe`. Nothing else in the crate does.
#![allow(unsafe_code)]

use std::io;
#[cfg(unix)]
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::path::Path;

#[cfg(unix)]
use nix::fcntl::{FcntlArg, FdFlag, fcntl};
#[cfg(unix)]
use nix::sys::socket::{ControlMessageOwned, MsgFlags, recvmsg};

/// Most descriptors accepted in one `recvmsg`; the helper sends at most one per message.
#[cfg(unix)]
pub(crate) const MAX_FDS_PER_READ: usize = 8;

/// Reads from a non-blocking stream socket, collecting SCM_RIGHTS descriptors into
/// `fds`. Returns the number of bytes read; 0 means end of stream.
///
/// macOS has no MSG_CMSG_CLOEXEC: a received descriptor is inheritable until FD_CLOEXEC is
/// set below. Children started meanwhile still never get it, because every child of the
/// daemon starts through `cm_platform::spawn_child`, which closes what it was not given.
#[cfg(unix)]
pub(crate) fn recv_with_fds(
    socket: BorrowedFd<'_>,
    buffer: &mut [u8],
    fds: &mut Vec<OwnedFd>,
) -> io::Result<usize> {
    let mut iov = [io::IoSliceMut::new(buffer)];
    let mut space = nix::cmsg_space!([RawFd; MAX_FDS_PER_READ]);
    let message = recvmsg::<()>(
        socket.as_raw_fd(),
        &mut iov,
        Some(&mut space),
        MsgFlags::empty(),
    )?;
    let mut received = Vec::new();
    for control in message.cmsgs()? {
        if let ControlMessageOwned::ScmRights(raw_fds) = control {
            for raw in raw_fds {
                // SAFETY: the kernel installed `raw` in our descriptor table for this
                // message; nothing else refers to it, so we are its only owner.
                received.push(unsafe { OwnedFd::from_raw_fd(raw) });
            }
        }
    }
    for fd in &received {
        fcntl(fd, FcntlArg::F_SETFD(FdFlag::FD_CLOEXEC))?;
    }
    if message.flags.contains(MsgFlags::MSG_CTRUNC) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "descriptors were truncated",
        ));
    }
    let bytes = message.bytes;
    fds.extend(received);
    Ok(bytes)
}

/// Copy-on-write clone (APFS). Fails with ENOTSUP/EXDEV where cloning is impossible.
#[cfg(target_os = "macos")]
pub(crate) fn clone_file(source: &Path, destination: &Path) -> io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    // From <sys/clonefile.h>; the libc crate does not export them.
    const CLONE_NOFOLLOW: u32 = 0x0001;
    const CLONE_NOOWNERCOPY: u32 = 0x0002;

    let source = CString::new(source.as_os_str().as_bytes())?;
    let destination = CString::new(destination.as_os_str().as_bytes())?;
    // SAFETY: both arguments are valid NUL-terminated strings that outlive the
    // call, and clonefile does not keep them.
    let result = unsafe {
        libc::clonefile(
            source.as_ptr(),
            destination.as_ptr(),
            CLONE_NOFOLLOW | CLONE_NOOWNERCOPY,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn clone_file(_source: &Path, _destination: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "copy-on-write clone is unavailable",
    ))
}

#[cfg(all(test, unix))]
mod tests {
    use std::io::Write;
    #[cfg(unix)]
    use std::os::fd::AsFd;
    use std::os::unix::net::UnixStream;

    #[cfg(unix)]
    use nix::sys::socket::{ControlMessage, sendmsg};

    use super::*;

    #[test]
    fn receives_several_descriptors_with_their_bytes() {
        let (sender, receiver) = UnixStream::pair().unwrap();
        let files: Vec<_> = (0..3).map(|_| tempfile::tempfile().unwrap()).collect();
        for (index, mut file) in files.iter().enumerate() {
            write!(file, "file {index}").unwrap();
        }
        let raw: Vec<RawFd> = files.iter().map(AsRawFd::as_raw_fd).collect();
        sendmsg::<()>(
            sender.as_raw_fd(),
            &[io::IoSlice::new(b"hello")],
            &[ControlMessage::ScmRights(&raw)],
            MsgFlags::empty(),
            None,
        )
        .unwrap();

        let mut buffer = [0u8; 16];
        let mut fds = Vec::new();
        let count = recv_with_fds(receiver.as_fd(), &mut buffer, &mut fds).unwrap();

        assert_eq!(&buffer[..count], b"hello");
        assert_eq!(fds.len(), 3);
        for (index, fd) in fds.into_iter().enumerate() {
            let flags = fcntl(&fd, FcntlArg::F_GETFD).unwrap();
            assert!(FdFlag::from_bits_truncate(flags).contains(FdFlag::FD_CLOEXEC));
            let mut file = std::fs::File::from(fd);
            let mut text = String::new();
            std::io::Seek::rewind(&mut file).unwrap();
            std::io::Read::read_to_string(&mut file, &mut text).unwrap();
            assert_eq!(text, format!("file {index}"));
        }
    }

    #[test]
    fn reports_end_of_stream() {
        let (sender, receiver) = UnixStream::pair().unwrap();
        drop(sender);
        let mut fds = Vec::new();
        assert_eq!(
            recv_with_fds(receiver.as_fd(), &mut [0u8; 4], &mut fds).unwrap(),
            0
        );
        assert!(fds.is_empty());
    }
}
