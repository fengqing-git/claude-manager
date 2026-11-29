#![allow(unsafe_code)]

use super::{
    Peer,
    container::Container,
    identity::{sid_text, token_information},
};
use std::io;
use std::mem::{offset_of, size_of};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::Storage::FileSystem::{READ_CONTROL, WRITE_DAC, WRITE_OWNER};
use windows_sys::Win32::System::Threading::OpenProcessToken;

pub(super) fn verify(process: HANDLE, peer: &Peer, container: &Container) -> io::Result<()> {
    let mut token = null_mut();
    let access = TOKEN_QUERY
        | if container.restricted.is_some() {
            READ_CONTROL | WRITE_DAC | WRITE_OWNER
        } else {
            0
        };
    // SAFETY: the process is still suspended and the token handle output is live.
    if unsafe { OpenProcessToken(process, access, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: successful API transferred this token handle.
    let token = unsafe { OwnedHandle::from_raw_handle(token) };
    if let Some(identity) = &container.restricted {
        return super::s4u::verify_child(process, token.as_raw_handle(), peer, identity);
    }
    let user = token_information(token.as_raw_handle(), TokenUser)?;
    // SAFETY: Windows initialized this aligned TokenUser result.
    if sid_text(unsafe { (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid })? != peer.sid {
        return Err(denied());
    }
    let kind = token_information(token.as_raw_handle(), TokenIsAppContainer)?;
    // SAFETY: TokenIsAppContainer returns a DWORD.
    if unsafe { *kind.as_ptr().cast::<u32>() } != 1 {
        return Err(denied());
    }
    let package = token_information(token.as_raw_handle(), TokenAppContainerSid)?;
    // SAFETY: Windows initialized this aligned TokenAppContainerSid result.
    let actual =
        unsafe { (*package.as_ptr().cast::<TOKEN_APPCONTAINER_INFORMATION>()).TokenAppContainer };
    if sid_text(actual)? != sid_text(container.package.pointer())? {
        return Err(denied());
    }
    let data = token_information(token.as_raw_handle(), TokenCapabilities)?;
    // SAFETY: Windows initialized the TOKEN_GROUPS count and array.
    let count = unsafe { *data.as_ptr().cast::<u32>() } as usize;
    let offset = offset_of!(TOKEN_GROUPS, Groups);
    if count != 2
        || offset + count * size_of::<SID_AND_ATTRIBUTES>() > data.len() * size_of::<usize>()
    {
        return Err(denied());
    }
    let mut actual = Vec::new();
    for index in 0..count {
        // SAFETY: the complete checked array lies in the aligned Windows output buffer.
        let item = unsafe {
            *data
                .as_ptr()
                .cast::<u8>()
                .add(offset)
                .cast::<SID_AND_ATTRIBUTES>()
                .add(index)
        };
        if item.Attributes & 4 == 0 {
            return Err(denied());
        }
        actual.push(sid_text(item.Sid)?);
    }
    let mut expected = vec![
        sid_text(container.assets.pointer())?,
        sid_text(container.private_network.pointer())?,
    ];
    expected.sort();
    actual.sort();
    if actual != expected {
        return Err(denied());
    }
    let integrity = token_information(token.as_raw_handle(), TokenIntegrityLevel)?;
    // SAFETY: Windows initialized the TOKEN_MANDATORY_LABEL result.
    let integrity = sid_text(unsafe {
        (*integrity.as_ptr().cast::<TOKEN_MANDATORY_LABEL>())
            .Label
            .Sid
    })?;
    if integrity != "S-1-16-4096" && integrity != "S-1-16-0" {
        return Err(denied());
    }
    Ok(())
}
fn denied() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "child security token differs from policy",
    )
}
