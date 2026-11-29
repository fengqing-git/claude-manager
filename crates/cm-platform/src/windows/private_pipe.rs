#![allow(unsafe_code)]

use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use tokio::net::windows::named_pipe::{NamedPipeServer, PipeMode, ServerOptions};
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_OVERLAPPED, SECURITY_ANONYMOUS};

use super::security::PrivateSecurity;

const BUFFER: u32 = 64 * 1024;

/// A connected duplex byte pipe only this user can open on this machine: the server end for
/// this process and an overlapped, non-inheritable client end to hand to one child.
pub async fn private_pipe() -> io::Result<(NamedPipeServer, File)> {
    let (server, client) = create()?;
    server.connect().await?;
    Ok((server, client))
}

fn create() -> io::Result<(NamedPipeServer, File)> {
    let name = format!(r"\\.\pipe\cm-browser-{}", uuid::Uuid::new_v4().simple());
    let security = PrivateSecurity::new()?;
    let mut attributes = security.attributes();
    let mut options = ServerOptions::new();
    options
        .first_pipe_instance(true)
        .max_instances(1)
        .pipe_mode(PipeMode::Byte)
        .reject_remote_clients(true)
        .in_buffer_size(BUFFER)
        .out_buffer_size(BUFFER);
    // SAFETY: attributes and its descriptor stay live for the call; the handle is not inheritable.
    let server = unsafe {
        options.create_with_security_attributes_raw(&name, (&raw mut attributes).cast())
    }?;
    let client = OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OVERLAPPED)
        .security_qos_flags(SECURITY_ANONYMOUS)
        .open(&name)?;
    Ok((server, client))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::os::windows::io::IntoRawHandle;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::windows::named_pipe::NamedPipeClient;

    use super::*;

    #[tokio::test]
    async fn pipes_are_connected_duplex_byte_streams() {
        let (mut server, client) = private_pipe().await.unwrap();
        // SAFETY: the handle is an overlapped pipe client owned by this test.
        let mut client =
            unsafe { NamedPipeClient::from_raw_handle(client.into_raw_handle()).unwrap() };
        server.write_all(b"to client").await.unwrap();
        let mut bytes = [0; 9];
        client.read_exact(&mut bytes).await.unwrap();
        assert_eq!(&bytes, b"to client");
        client.write_all(b"to server").await.unwrap();
        server.read_exact(&mut bytes).await.unwrap();
        assert_eq!(&bytes, b"to server");
    }
}
