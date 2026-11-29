#![allow(unsafe_code)]

use std::io;
use std::mem::{offset_of, size_of};
use std::net::{Ipv4Addr, SocketAddr};
use windows_sys::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCP_STATE_LISTEN, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
    TCP_TABLE_OWNER_PID_ALL,
};
use windows_sys::Win32::Networking::WinSock::AF_INET;

pub fn tcp_owner(local: SocketAddr, remote: SocketAddr) -> io::Result<Option<u32>> {
    let (SocketAddr::V4(local), SocketAddr::V4(remote)) = (local, remote) else {
        return Err(io::Error::other("only IPv4 transport is allowed"));
    };
    Ok(rows()?
        .into_iter()
        .find(|v| {
            address(v.dwLocalAddr) == *local.ip()
                && port(v.dwLocalPort) == local.port()
                && address(v.dwRemoteAddr) == *remote.ip()
                && port(v.dwRemotePort) == remote.port()
        })
        .map(|v| v.dwOwningPid))
}
pub(super) fn require_listeners(pid: u32, ports: [u16; 2]) -> io::Result<()> {
    let rows = rows()?;
    if ports
        .into_iter()
        .all(|p| rows.iter().any(|r| listens(r, pid, p)))
    {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "NIC listener is not owned by the authenticated client",
        ))
    }
}
/// Whether `row` is `pid`'s loopback listener on `local_port`. Some Windows builds (the
/// November 2026 updates among them) report state 0 for listening sockets; an unconnected
/// row of that kind is accepted too.
fn listens(row: &MIB_TCPROW_OWNER_PID, pid: u32, local_port: u16) -> bool {
    let unconnected = row.dwState == 0 && row.dwRemoteAddr == 0 && port(row.dwRemotePort) == 0;
    row.dwOwningPid == pid
        && (row.dwState == MIB_TCP_STATE_LISTEN as u32 || unconnected)
        && address(row.dwLocalAddr).is_loopback()
        && port(row.dwLocalPort) == local_port
}

fn address(v: u32) -> Ipv4Addr {
    Ipv4Addr::from(v.to_ne_bytes())
}
fn port(v: u32) -> u16 {
    u16::from_be(v as u16)
}
fn rows() -> io::Result<Vec<MIB_TCPROW_OWNER_PID>> {
    let mut bytes = 0;
    // SAFETY: standard size query for a local read-only table.
    let result = unsafe {
        GetExtendedTcpTable(
            std::ptr::null_mut(),
            &mut bytes,
            0,
            AF_INET as u32,
            TCP_TABLE_OWNER_PID_ALL,
            0,
        )
    };
    if result != 0 && result != ERROR_INSUFFICIENT_BUFFER {
        return Err(io::Error::from_raw_os_error(result as i32));
    }
    for _ in 0..3 {
        if !(4..=8 * 1024 * 1024).contains(&bytes) {
            return Err(io::Error::other("TCP table exceeds bound"));
        }
        let allocated = bytes as usize;
        let mut output = vec![0usize; allocated.div_ceil(size_of::<usize>())];
        // SAFETY: output is aligned and contains at least the supplied byte size.
        let result = unsafe {
            GetExtendedTcpTable(
                output.as_mut_ptr().cast(),
                &mut bytes,
                0,
                AF_INET as u32,
                TCP_TABLE_OWNER_PID_ALL,
                0,
            )
        };
        if result == ERROR_INSUFFICIENT_BUFFER {
            continue;
        }
        if result != 0 {
            return Err(io::Error::from_raw_os_error(result as i32));
        }
        if bytes as usize > allocated {
            return Err(io::Error::other("invalid TCP table extent"));
        }
        // SAFETY: the first DWORD was initialized and the table has at least four bytes.
        let count = unsafe { *output.as_ptr().cast::<u32>() } as usize;
        let offset = offset_of!(MIB_TCPTABLE_OWNER_PID, table);
        if count > (bytes as usize).saturating_sub(offset) / size_of::<MIB_TCPROW_OWNER_PID>() {
            return Err(io::Error::other("truncated TCP table"));
        }
        let mut rows = Vec::with_capacity(count);
        for i in 0..count {
            // SAFETY: every fixed-size row lies within the checked table length.
            rows.push(unsafe {
                output
                    .as_ptr()
                    .cast::<u8>()
                    .add(offset + i * size_of::<MIB_TCPROW_OWNER_PID>())
                    .cast::<MIB_TCPROW_OWNER_PID>()
                    .read_unaligned()
            });
        }
        return Ok(rows);
    }
    Err(io::Error::other("TCP table changed repeatedly"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::NetworkManagement::IpHelper::MIB_TCP_STATE_ESTAB;

    fn row(state: u32, local_port: u16, remote: (Ipv4Addr, u16), pid: u32) -> MIB_TCPROW_OWNER_PID {
        MIB_TCPROW_OWNER_PID {
            dwState: state,
            dwLocalAddr: u32::from_ne_bytes(Ipv4Addr::LOCALHOST.octets()),
            dwLocalPort: u32::from(local_port.to_be()),
            dwRemoteAddr: u32::from_ne_bytes(remote.0.octets()),
            dwRemotePort: u32::from(remote.1.to_be()),
            dwOwningPid: pid,
        }
    }

    #[test]
    fn a_listener_counts_whether_windows_reports_listen_or_state_zero() {
        let unspecified = (Ipv4Addr::UNSPECIFIED, 0);
        assert!(listens(
            &row(MIB_TCP_STATE_LISTEN as u32, 4000, unspecified, 7),
            7,
            4000
        ));
        assert!(listens(&row(0, 4000, unspecified, 7), 7, 4000));
    }

    #[test]
    fn connected_foreign_or_other_port_rows_do_not_count() {
        let unspecified = (Ipv4Addr::UNSPECIFIED, 0);
        let peer = (Ipv4Addr::LOCALHOST, 5000);
        assert!(!listens(&row(0, 4000, peer, 7), 7, 4000));
        assert!(!listens(
            &row(MIB_TCP_STATE_ESTAB as u32, 4000, peer, 7),
            7,
            4000
        ));
        assert!(!listens(
            &row(MIB_TCP_STATE_LISTEN as u32, 4000, unspecified, 8),
            7,
            4000
        ));
        assert!(!listens(
            &row(MIB_TCP_STATE_LISTEN as u32, 4001, unspecified, 7),
            7,
            4000
        ));
        let mut outside = row(MIB_TCP_STATE_LISTEN as u32, 4000, unspecified, 7);
        outside.dwLocalAddr = u32::from_ne_bytes([192, 168, 1, 2]);
        assert!(!listens(&outside, 7, 4000));
    }
}
