//! Win32 operations needed by the managed QEMU transport.
#![allow(unsafe_code)]

use std::fs::File;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::os::windows::io::AsRawHandle;
use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_ALL,
};
use windows_sys::Win32::Networking::WinSock::AF_INET;
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::FSCTL_SET_SPARSE;

/// Checks the reverse connection tuple: the accepted peer must belong to our QEMU child.
pub(super) fn peer_is_child(stream: &tokio::net::TcpStream, child_pid: u32) -> io::Result<bool> {
    let (SocketAddr::V4(local), SocketAddr::V4(peer)) = (stream.local_addr()?, stream.peer_addr()?)
    else {
        return Ok(false);
    };
    if !local.ip().is_loopback() || !peer.ip().is_loopback() {
        return Ok(false);
    }
    let mut size = 0u32;
    // SAFETY: null output asks Windows for the required byte count; size is writable.
    let result = unsafe {
        GetExtendedTcpTable(
            std::ptr::null_mut(),
            &mut size,
            0,
            AF_INET as u32,
            TCP_TABLE_OWNER_PID_ALL,
            0,
        )
    };
    if result != ERROR_INSUFFICIENT_BUFFER {
        return Err(io::Error::from_raw_os_error(result as i32));
    }
    for _ in 0..4 {
        if size as usize > 16 * 1024 * 1024 {
            return Err(io::Error::other("TCP ownership table exceeds limit"));
        }
        let mut storage = vec![0u32; (size as usize).div_ceil(4)];
        let allocation = storage.len() * 4;
        // SAFETY: storage is aligned and owns at least size bytes; the API reports growth.
        let result = unsafe {
            GetExtendedTcpTable(
                storage.as_mut_ptr().cast(),
                &mut size,
                0,
                AF_INET as u32,
                TCP_TABLE_OWNER_PID_ALL,
                0,
            )
        };
        if result == ERROR_INSUFFICIENT_BUFFER {
            continue;
        }
        if result != NO_ERROR {
            return Err(io::Error::from_raw_os_error(result as i32));
        }
        let offset = std::mem::offset_of!(MIB_TCPTABLE_OWNER_PID, table);
        if allocation < offset {
            return Err(io::Error::other("truncated TCP ownership table"));
        }
        let count = storage[0] as usize;
        if count > (allocation - offset) / std::mem::size_of::<MIB_TCPROW_OWNER_PID>() {
            return Err(io::Error::other("truncated TCP ownership rows"));
        }
        for index in 0..count {
            // SAFETY: count and every row's complete byte range were checked above.
            let row = unsafe {
                std::ptr::read_unaligned(
                    storage
                        .as_ptr()
                        .cast::<u8>()
                        .add(offset + index * std::mem::size_of::<MIB_TCPROW_OWNER_PID>())
                        .cast::<MIB_TCPROW_OWNER_PID>(),
                )
            };
            if address(row.dwLocalAddr, row.dwLocalPort) == peer
                && address(row.dwRemoteAddr, row.dwRemotePort) == local
            {
                return Ok(row.dwOwningPid == child_pid);
            }
        }
        return Ok(false);
    }
    Err(io::Error::other("TCP ownership table kept changing"))
}

fn address(ip: u32, port: u32) -> SocketAddrV4 {
    SocketAddrV4::new(Ipv4Addr::from(ip.to_ne_bytes()), u16::from_be(port as u16))
}

pub(crate) fn mark_sparse(file: &File) -> io::Result<()> {
    let mut returned = 0u32;
    // SAFETY: the handle is owned and valid; FSCTL_SET_SPARSE with no input enables sparse allocation.
    if unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            FSCTL_SET_SPARSE,
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Bytes the file takes on its volume: for a sparse file, only the ranges written.
pub(crate) fn allocated_bytes(file: &File) -> io::Result<u64> {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_STANDARD_INFO, FileStandardInfo, GetFileInformationByHandleEx,
    };
    let mut information = FILE_STANDARD_INFO::default();
    // SAFETY: the handle is owned and valid; the buffer is a writable FILE_STANDARD_INFO.
    if unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileStandardInfo,
            (&mut information as *mut FILE_STANDARD_INFO).cast(),
            std::mem::size_of::<FILE_STANDARD_INFO>() as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(u64::try_from(information.AllocationSize).unwrap_or(0))
}

pub(crate) fn verify_regular(file: &File) -> io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        GetFileInformationByHandle,
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: file is an open handle and info is the exact writable Win32 structure.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if info.nNumberOfLinks != 1
        || info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) != 0
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "QEMU files must be regular, non-reparse, single-link files",
        ));
    }
    Ok(())
}

pub(crate) fn rename_new(source: &std::path::Path, target: &std::path::Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW};
    let wide = |path: &std::path::Path| -> io::Result<Vec<u16>> {
        let mut value: Vec<_> = path.as_os_str().encode_wide().collect();
        if value.contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "path contains NUL",
            ));
        }
        value.push(0);
        Ok(value)
    };
    let source = wide(source)?;
    let target = wide(target)?;
    // SAFETY: both paths are NUL-terminated for the duration. Without REPLACE_EXISTING
    // or COPY_ALLOWED this is a same-volume, no-replace installation.
    if unsafe { MoveFileExW(source.as_ptr(), target.as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
