#![allow(unsafe_code)]

use std::io::{self, IoSlice};
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;

use nix::fcntl::{FcntlArg, FdFlag, fcntl};
use nix::sys::socket::{ControlMessage, MsgFlags, sendmsg};

const MAX_FDS: usize = 64;

#[cfg(test)]
pub(super) fn inheritable_test_descriptor(source: BorrowedFd<'_>) -> io::Result<OwnedFd> {
    let descriptor = fcntl(source, FcntlArg::F_DUPFD(512))?;
    // SAFETY: F_DUPFD created a new exclusively owned descriptor.
    Ok(unsafe { OwnedFd::from_raw_fd(descriptor) })
}

pub fn register_browser_socket(
    socket: UnixStream,
) -> io::Result<tokio::io::unix::AsyncFd<UnixStream>> {
    socket.set_nonblocking(true)?;
    // SAFETY: UnixStream owns the socket for the entire registration and its descriptor cannot change.
    unsafe { tokio::io::unix::AsyncFd::register(socket) }.map_err(io::Error::other)
}

pub fn receive_with_fds(
    socket: BorrowedFd<'_>,
    buffer: &mut [u8],
) -> io::Result<(usize, Vec<OwnedFd>)> {
    let mut vector = libc::iovec {
        iov_base: buffer.as_mut_ptr().cast(),
        iov_len: buffer.len(),
    };
    // Darwin externalizes rights before truncating control data; receive the complete mbuf first.
    let mut ancillary = [0usize; 512];
    // SAFETY: zero is a valid empty msghdr; all nonempty buffers are assigned below.
    let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
    message.msg_iov = &mut vector;
    message.msg_iovlen = 1;
    message.msg_control = ancillary.as_mut_ptr().cast();
    message.msg_controllen = std::mem::size_of_val(&ancillary) as libc::socklen_t;
    // SAFETY: message points to live writable data and ancillary buffers of the stated lengths.
    let received = unsafe { libc::recvmsg(socket.as_raw_fd(), &mut message, libc::MSG_DONTWAIT) };
    if received < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut descriptors = Vec::new();
    let mut invalid = message.msg_flags & (libc::MSG_CTRUNC | libc::MSG_TRUNC) != 0;
    let available = (message.msg_controllen as usize).min(std::mem::size_of_val(&ancillary));
    let mut offset = 0;
    // SAFETY: CMSG_LEN(0) computes the platform's header offset without dereferencing pointers.
    let data_offset = unsafe { libc::CMSG_LEN(0) } as usize;
    while offset + std::mem::size_of::<libc::cmsghdr>() <= available {
        // SAFETY: the complete header is within the initialized ancillary buffer.
        let header = unsafe {
            std::ptr::read_unaligned(
                ancillary
                    .as_ptr()
                    .cast::<u8>()
                    .add(offset)
                    .cast::<libc::cmsghdr>(),
            )
        };
        let length = header.cmsg_len as usize;
        if length < data_offset {
            invalid = true;
            break;
        }
        let bounded = length.min(available - offset);
        if bounded < data_offset {
            invalid = true;
            break;
        }
        if header.cmsg_level == libc::SOL_SOCKET && header.cmsg_type == libc::SCM_RIGHTS {
            let payload = bounded - data_offset;
            invalid |= !payload.is_multiple_of(std::mem::size_of::<RawFd>());
            for index in 0..payload / std::mem::size_of::<RawFd>() {
                // SAFETY: every complete fd value is inside the bounded kernel-written payload.
                let value = unsafe {
                    std::ptr::read_unaligned(
                        ancillary
                            .as_ptr()
                            .cast::<u8>()
                            .add(offset + data_offset + index * std::mem::size_of::<RawFd>())
                            .cast::<RawFd>(),
                    )
                };
                if value < 0 {
                    invalid = true;
                    continue;
                }
                // SAFETY: recvmsg installed each SCM_RIGHTS descriptor and transferred its ownership.
                let descriptor = unsafe { OwnedFd::from_raw_fd(value) };
                invalid |= fcntl(&descriptor, FcntlArg::F_SETFD(FdFlag::FD_CLOEXEC)).is_err();
                descriptors.push(descriptor);
            }
        } else {
            invalid = true;
        }
        if length > available - offset {
            invalid = true;
            break;
        }
        // SAFETY: the payload length is bounded by the fixed ancillary buffer.
        let step = unsafe { libc::CMSG_SPACE((length - data_offset) as u32) } as usize;
        if step == 0 {
            invalid = true;
            break;
        }
        offset += step;
    }
    if invalid || descriptors.len() > MAX_FDS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "truncated browser IPC message",
        ));
    }
    Ok((received as usize, descriptors))
}

pub fn send_with_fds(
    socket: BorrowedFd<'_>,
    buffer: &[u8],
    descriptors: &[BorrowedFd<'_>],
) -> io::Result<usize> {
    if buffer.is_empty() || descriptors.len() > MAX_FDS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid browser IPC frame",
        ));
    }
    let enabled: libc::c_int = 1;
    // SAFETY: socket is borrowed and the option points to a live integer of the required size.
    let status = unsafe {
        libc::setsockopt(
            socket.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_NOSIGPIPE,
            std::ptr::from_ref(&enabled).cast(),
            std::mem::size_of_val(&enabled) as libc::socklen_t,
        )
    };
    if status != 0 {
        return Err(io::Error::last_os_error());
    }
    let vectors = [IoSlice::new(buffer)];
    let raw: Vec<_> = descriptors.iter().map(AsRawFd::as_raw_fd).collect();
    let controls = [ControlMessage::ScmRights(&raw)];
    Ok(sendmsg::<()>(
        socket.as_raw_fd(),
        &vectors,
        if raw.is_empty() { &[] } else { &controls },
        MsgFlags::MSG_DONTWAIT,
        None,
    )?)
}
