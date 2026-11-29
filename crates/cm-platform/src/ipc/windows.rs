#![allow(unsafe_code)]

use std::io;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::pin::Pin;
use std::task::{Context, Poll};

use crate::windows::security::{PrivateSecurity, current_sid, owned, process_sid};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};
use tokio::sync::Mutex;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId};
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

pub struct Listener {
    name: String,
    next: Mutex<NamedPipeServer>,
}

impl Listener {
    pub fn bind(path: &Path) -> io::Result<Self> {
        let name = pipe_name(path)?;
        let next = create_server(&name, true)?;
        Ok(Self {
            name,
            next: Mutex::new(next),
        })
    }
    pub async fn accept(&self) -> io::Result<Stream> {
        let mut next = self.next.lock().await;
        next.connect().await?;
        // Keep an instance alive at every point, preventing namespace squatting.
        let replacement = create_server(&self.name, false)?;
        let connected = std::mem::replace(&mut *next, replacement);
        authenticate(connected.as_raw_handle(), false)?;
        Ok(Stream::Server(connected))
    }
}

pub async fn connect(path: &Path) -> io::Result<Stream> {
    let client = ClientOptions::new().open(pipe_name(path)?)?;
    authenticate(client.as_raw_handle(), true)?;
    Ok(Stream::Client(client))
}

fn pipe_name(path: &Path) -> io::Result<String> {
    use std::os::windows::ffi::OsStrExt;
    if !path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "IPC endpoint must be absolute",
        ));
    }
    let mut digest = Sha256::new();
    digest.update(current_sid()?.as_bytes());
    for unit in path.as_os_str().encode_wide() {
        digest.update(unit.to_le_bytes());
    }
    let hash: String = digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok(format!(r"\\.\pipe\claude-manager-{hash}"))
}

fn create_server(name: &str, first: bool) -> io::Result<NamedPipeServer> {
    let security = PrivateSecurity::new()?;
    let mut attributes = security.attributes();
    // SAFETY: the private descriptor and attributes stay live through the synchronous call.
    unsafe {
        ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(
                name,
                (&mut attributes as *mut windows_sys::Win32::Security::SECURITY_ATTRIBUTES).cast(),
            )
    }
}

/// The process at the other end: for a client, the one that serves the pipe.
pub fn peer_process_id(stream: &Stream) -> io::Result<u32> {
    let mut pid = 0;
    // SAFETY: the pipe handle is live for the borrow; pid is writable for one process ID.
    let status = unsafe {
        match stream {
            Stream::Client(pipe) => GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid),
            Stream::Server(pipe) => GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut pid),
        }
    };
    if status == 0 {
        return Err(io::Error::last_os_error());
    }
    if pid == 0 {
        return Err(io::Error::other("the peer has no process id"));
    }
    Ok(pid)
}

fn authenticate(pipe: HANDLE, server: bool) -> io::Result<()> {
    let mut pid = 0;
    // SAFETY: pipe is a live connected handle; pid is writable for one process ID.
    let status = unsafe {
        if server {
            GetNamedPipeServerProcessId(pipe, &mut pid)
        } else {
            GetNamedPipeClientProcessId(pipe, &mut pid)
        }
    };
    if status == 0 {
        return Err(io::Error::last_os_error());
    }
    if pid == 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "IPC peer has no process identity",
        ));
    }
    // SAFETY: limited query access never grants mutation of the peer process.
    let process = owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) })?;
    let sid = process_sid(process.as_raw_handle())?;
    let mut after = 0;
    // SAFETY: the pipe remains connected and after is valid writable storage.
    let status = unsafe {
        if server {
            GetNamedPipeServerProcessId(pipe, &mut after)
        } else {
            GetNamedPipeClientProcessId(pipe, &mut after)
        }
    };
    if status == 0 {
        return Err(io::Error::last_os_error());
    }
    if pid != after || sid != current_sid()? {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "IPC peer identity changed or belongs to another user",
        ));
    }
    Ok(())
}

pub enum Stream {
    Client(NamedPipeClient),
    Server(NamedPipeServer),
}
impl AsyncRead for Stream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Client(stream) => Pin::new(stream).poll_read(cx, buf),
            Self::Server(stream) => Pin::new(stream).poll_read(cx, buf),
        }
    }
}
impl AsyncWrite for Stream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Self::Client(stream) => Pin::new(stream).poll_write(cx, data),
            Self::Server(stream) => Pin::new(stream).poll_write(cx, data),
        }
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Client(stream) => Pin::new(stream).poll_flush(cx),
            Self::Server(stream) => Pin::new(stream).poll_flush(cx),
        }
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Client(stream) => Pin::new(stream).poll_shutdown(cx),
            Self::Server(stream) => Pin::new(stream).poll_shutdown(cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn private_pipe_round_trip_and_exclusive_first_instance() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("daemon");
        let server = Listener::bind(&path).unwrap();
        assert!(Listener::bind(&path).is_err());
        let mut client = connect(&path).await.unwrap();
        let mut accepted = server.accept().await.unwrap();
        assert_eq!(peer_process_id(&client).unwrap(), std::process::id());
        client.write_all(b"hello").await.unwrap();
        let mut data = [0; 5];
        accepted.read_exact(&mut data).await.unwrap();
        assert_eq!(&data, b"hello");
    }
    #[tokio::test]
    async fn denies_an_anonymous_local_client() {
        use windows_sys::Win32::Security::{ImpersonateAnonymousToken, RevertToSelf};
        use windows_sys::Win32::System::Threading::GetCurrentThread;
        struct Revert;
        impl Drop for Revert {
            fn drop(&mut self) {
                // SAFETY: this guard stays on the same dedicated thread without awaiting.
                if unsafe { RevertToSelf() } == 0 {
                    std::process::abort();
                }
            }
        }
        let directory = tempfile::tempdir().unwrap();
        let endpoint = directory.path().join("private");
        let _listener = Listener::bind(&endpoint).unwrap();
        let name = pipe_name(&endpoint).unwrap();
        let runtime = tokio::runtime::Handle::current();
        let error = std::thread::spawn(move || {
            let _entered = runtime.enter();
            // SAFETY: only this dedicated test thread changes identity; the guard reverts it.
            assert_ne!(unsafe { ImpersonateAnonymousToken(GetCurrentThread()) }, 0);
            let _revert = Revert;
            match ClientOptions::new().open(name) {
                Ok(_) => panic!("an anonymous client opened the private pipe"),
                Err(error) => error,
            }
        })
        .join()
        .unwrap();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn endpoints_are_profile_specific_and_not_remote() {
        assert!(pipe_name(Path::new("relative")).is_err());
        let dir = tempfile::tempdir().unwrap();
        assert_ne!(
            pipe_name(&dir.path().join("a")).unwrap(),
            pipe_name(&dir.path().join("b")).unwrap()
        );
        assert!(
            pipe_name(&dir.path().join("a"))
                .unwrap()
                .starts_with(r"\\.\pipe\")
        );
    }
}
