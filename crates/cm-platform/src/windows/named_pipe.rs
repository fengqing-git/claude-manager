//! A named pipe that only programs of the current Windows user can open, served under a name
//! somebody else may have chosen, and which process is at its other end.
//!
//! This file stands on its own, so that a program that can't depend on this crate can carry it
//! as it is: it uses the standard library, tokio (`net`, `sync`) and windows-sys
//! (`Win32_Foundation`, `Win32_Security`, `Win32_Security_Authorization`, `Win32_System_Pipes`,
//! `Win32_System_Threading`), and nothing else of this crate.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null_mut;

use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};
use tokio::sync::Mutex;
use windows_sys::Win32::Foundation::{HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    EqualSid, GetTokenInformation, PSID, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::System::Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// Serves one pipe. Programs of other users, and other computers, can't open it.
pub struct PipeListener {
    name: String,
    /// The instance the next program connects to.
    next: Mutex<NamedPipeServer>,
}

impl PipeListener {
    /// Starts serving `name`, a pipe's whole name (`\\.\pipe\…`). Fails when somebody serves it
    /// already: what connects there is theirs, so take another name then.
    pub fn bind(name: &str) -> io::Result<Self> {
        Ok(Self {
            name: name.to_owned(),
            next: Mutex::new(instance(name, true)?),
        })
    }

    /// Waits for a program to connect, and checks that it runs as this user. An error is about
    /// that program alone, such as one that has hung up already: go on with the next.
    pub async fn accept(&self) -> io::Result<NamedPipeServer> {
        let mut next = self.next.lock().await;
        let connected = next.connect().await;
        // One instance always waits, so that nobody else can take the name in between.
        let server = std::mem::replace(&mut *next, instance(&self.name, false)?);
        drop(next);
        connected?;
        check_user(server.as_raw_handle(), GetNamedPipeClientProcessId)?;
        Ok(server)
    }
}

/// Opens the pipe `name`, once the program that serves it is known to run as this user.
/// `ERROR_PIPE_BUSY` (231) while it has no instance waiting: try again a little later.
pub fn connect(name: &str) -> io::Result<NamedPipeClient> {
    let client = ClientOptions::new().open(name)?;
    check_user(client.as_raw_handle(), GetNamedPipeServerProcessId)?;
    Ok(client)
}

/// The process that connected to a pipe this program serves.
pub fn client_process_id(server: &NamedPipeServer) -> io::Result<u32> {
    process_id(server.as_raw_handle(), GetNamedPipeClientProcessId)
}

/// The process that serves the pipe this program connected to.
pub fn server_process_id(client: &NamedPipeClient) -> io::Result<u32> {
    process_id(client.as_raw_handle(), GetNamedPipeServerProcessId)
}

type AskProcessId = unsafe extern "system" fn(HANDLE, *mut u32) -> i32;

fn instance(name: &str, is_first: bool) -> io::Result<NamedPipeServer> {
    let security = OnlyThisUser::new()?;
    let mut attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: security.0.0,
        bInheritHandle: 0,
    };
    // SAFETY: the attributes and the descriptor they point to outlive the call.
    unsafe {
        ServerOptions::new()
            .first_pipe_instance(is_first)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(name, (&raw mut attributes).cast())
    }
}

fn process_id(pipe: HANDLE, ask: AskProcessId) -> io::Result<u32> {
    let mut id = 0;
    // SAFETY: the pipe is open for the call, and id is writable.
    if unsafe { ask(pipe, &mut id) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if id == 0 {
        return Err(io::Error::other("the pipe's other end has no process id"));
    }
    Ok(id)
}

fn check_user(pipe: HANDLE, ask: AskProcessId) -> io::Result<()> {
    let id = process_id(pipe, ask)?;
    // SAFETY: the access asked for can't change anything of that process.
    let process = owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id) })?;
    let is_same_user = User::of(process.as_raw_handle())?.is(&User::current()?);
    if is_same_user && process_id(pipe, ask)? == id {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::PermissionDenied,
        "the pipe's other end belongs to another user",
    ))
}

fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call that just made the handle left it to us to close.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// Who a process runs as: its token's `TOKEN_USER`, in a buffer aligned for it that also holds
/// the SID it points to.
struct User(Vec<usize>);

impl User {
    fn current() -> io::Result<Self> {
        // SAFETY: the pseudo handle is always valid and is never closed.
        Self::of(unsafe { GetCurrentProcess() })
    }

    fn of(process: HANDLE) -> io::Result<Self> {
        let mut token = null_mut();
        // SAFETY: the process is open, and token is writable.
        if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = owned(token)?;
        let mut size = 0;
        // SAFETY: without a buffer this only asks for the size, and so always fails.
        unsafe {
            GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut size);
        }
        if (size as usize) < size_of::<TOKEN_USER>() {
            return Err(io::Error::last_os_error());
        }
        let mut data = vec![0_usize; (size as usize).div_ceil(size_of::<usize>())];
        // SAFETY: data has at least the size given, aligned for TOKEN_USER.
        let status = unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                data.as_mut_ptr().cast(),
                size,
                &mut size,
            )
        };
        if status == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(data))
    }

    fn sid(&self) -> PSID {
        // SAFETY: the buffer holds the TOKEN_USER that a successful query wrote.
        unsafe { (*self.0.as_ptr().cast::<TOKEN_USER>()).User.Sid }
    }

    fn is(&self, other: &Self) -> bool {
        // SAFETY: both SIDs are valid and live in the buffers borrowed here.
        unsafe { EqualSid(self.sid(), other.sid()) != 0 }
    }

    /// The SID as security descriptors write it, such as `S-1-5-21-…-1001`.
    fn text(&self) -> io::Result<String> {
        let mut text = null_mut();
        // SAFETY: the SID is valid, and text is writable.
        if unsafe { ConvertSidToStringSidW(self.sid(), &mut text) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let allocation = Allocated(text.cast());
        let mut units = Vec::new();
        // SAFETY: Windows ended the text it wrote with a zero.
        while let unit @ 1.. = unsafe { *text.add(units.len()) } {
            units.push(unit);
        }
        drop(allocation);
        String::from_utf16(&units).map_err(io::Error::other)
    }
}

/// Something Windows allocated for the caller to free.
struct Allocated(*mut c_void);

impl Drop for Allocated {
    fn drop(&mut self) {
        // SAFETY: allocated by Windows with LocalAlloc, and freed only here.
        unsafe { LocalFree(self.0) };
    }
}

/// A security descriptor that gives this user everything and nobody else anything.
struct OnlyThisUser(Allocated);

impl OnlyThisUser {
    fn new() -> io::Result<Self> {
        let user = User::current()?.text()?;
        let text: Vec<u16> = format!("O:{user}G:{user}D:P(A;OICI;GA;;;{user})")
            .encode_utf16()
            .chain([0])
            .collect();
        let mut descriptor = null_mut();
        // SAFETY: the text ends with a zero, and descriptor is writable.
        let status = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            )
        };
        if status == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(Allocated(descriptor)))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::time::Duration;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    /// A name no other test, and no other run of them, uses.
    fn name(test: &str) -> String {
        format!(
            r"\\.\pipe\claude-manager-test-{}-{test}",
            std::process::id()
        )
    }

    #[tokio::test]
    async fn carries_bytes_both_ways_and_knows_both_processes() {
        let name = name("bytes");
        let listener = PipeListener::bind(&name).unwrap();
        let mut client = connect(&name).unwrap();
        let mut server = listener.accept().await.unwrap();
        assert_eq!(server_process_id(&client).unwrap(), std::process::id());
        assert_eq!(client_process_id(&server).unwrap(), std::process::id());
        client.write_all(b"hello").await.unwrap();
        let mut bytes = [0; 5];
        server.read_exact(&mut bytes).await.unwrap();
        assert_eq!(&bytes, b"hello");
        server.write_all(b"world").await.unwrap();
        client.read_exact(&mut bytes).await.unwrap();
        assert_eq!(&bytes, b"world");
    }

    #[tokio::test]
    async fn refuses_a_name_somebody_serves() {
        let name = name("taken");
        let listener = PipeListener::bind(&name).unwrap();
        assert!(PipeListener::bind(&name).is_err());
        drop(listener);
        assert!(PipeListener::bind(&name).is_ok());
    }

    #[tokio::test]
    async fn goes_on_after_a_program_that_hung_up_at_once() {
        let name = name("gone");
        let listener = PipeListener::bind(&name).unwrap();
        drop(connect(&name).unwrap());
        // That program may still count as connected, or as an error; either way the next one is
        // served.
        let _ = listener.accept().await;
        let mut client = connect(&name).unwrap();
        let mut server = listener.accept().await.unwrap();
        client.write_all(b"x").await.unwrap();
        let mut byte = [0; 1];
        server.read_exact(&mut byte).await.unwrap();
        assert_eq!(&byte, b"x");
    }

    #[tokio::test]
    async fn serves_many_programs_at_once() {
        let name = name("many");
        let listener = PipeListener::bind(&name).unwrap();
        let mut open = Vec::new();
        for _ in 0..64 {
            let client = connect(&name).unwrap();
            let server = tokio::time::timeout(Duration::from_secs(5), listener.accept())
                .await
                .unwrap()
                .unwrap();
            open.push((client, server));
        }
        assert_eq!(open.len(), 64);
    }
}
