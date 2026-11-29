#![allow(unsafe_code)]

use std::io;
use std::os::windows::io::AsRawHandle;
use std::time::Duration;
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};
use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;

use super::InstalledRelease;
use crate::protocol::{self, Envelope, Event, Request, VERSION};

pub struct Connection {
    pipe: NamedPipeClient,
    decoder: crate::frame::Decoder,
}

impl Connection {
    pub async fn connect(release: &InstalledRelease) -> io::Result<Self> {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        let pipe = loop {
            match ClientOptions::new().open(protocol::PIPE) {
                Ok(pipe) => break pipe,
                Err(error)
                    if error.raw_os_error() == Some(231)
                        && tokio::time::Instant::now() < deadline =>
                {
                    tokio::time::sleep(Duration::from_millis(25)).await
                }
                Err(error) => return Err(error),
            }
        };
        let mut pid = 0;
        // SAFETY: this connected handle remains live during the kernel peer query.
        if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) } == 0 {
            return Err(io::Error::last_os_error());
        }
        super::service_control::verify_server(pid, release)?;
        Ok(Self {
            pipe,
            decoder: Default::default(),
        })
    }

    pub async fn start_linux(&mut self, configuration: crate::linux::Linux) -> io::Result<Event> {
        configuration.validate()?;
        protocol::write(
            &mut self.pipe,
            &Envelope {
                version: VERSION,
                request: Request::StartLinux(Box::new(configuration)),
            },
        )
        .await?;
        tokio::time::timeout(Duration::from_secs(30), self.decoder.read(&mut self.pipe))
            .await
            .map_err(io::Error::other)?
    }
    /// Asks the service to cut the installed browser's direct network access.
    pub async fn prepare_browser(&mut self) -> io::Result<Event> {
        protocol::write(
            &mut self.pipe,
            &Envelope {
                version: VERSION,
                request: Request::PrepareBrowser,
            },
        )
        .await?;
        tokio::time::timeout(Duration::from_secs(30), self.decoder.read(&mut self.pipe))
            .await
            .map_err(io::Error::other)?
    }

    pub fn split(self) -> (Reader, Writer) {
        let (reader, writer) = tokio::io::split(self.pipe);
        (
            Reader {
                pipe: reader,
                decoder: self.decoder,
            },
            Writer(writer),
        )
    }
    pub async fn qmp(
        &mut self,
        lease: uuid::Uuid,
        command: crate::linux::QmpCommand,
        id: u64,
    ) -> io::Result<()> {
        protocol::write(
            &mut self.pipe,
            &Envelope {
                version: VERSION,
                request: Request::Qmp { lease, command, id },
            },
        )
        .await
    }
    pub async fn next(&mut self) -> io::Result<Event> {
        self.decoder.read(&mut self.pipe).await
    }

    pub async fn stop(&mut self, lease: uuid::Uuid) -> io::Result<()> {
        protocol::write(
            &mut self.pipe,
            &Envelope {
                version: VERSION,
                request: Request::Stop { lease },
            },
        )
        .await
    }
}

pub struct Reader {
    pipe: tokio::io::ReadHalf<NamedPipeClient>,
    decoder: crate::frame::Decoder,
}
impl Reader {
    pub async fn next(&mut self) -> io::Result<Event> {
        self.decoder.read(&mut self.pipe).await
    }
}
pub struct Writer(tokio::io::WriteHalf<NamedPipeClient>);
impl Writer {
    pub async fn qmp(
        &mut self,
        lease: uuid::Uuid,
        command: crate::linux::QmpCommand,
        id: u64,
    ) -> io::Result<()> {
        protocol::write(
            &mut self.0,
            &Envelope {
                version: VERSION,
                request: Request::Qmp { lease, command, id },
            },
        )
        .await
    }
    pub async fn stop(&mut self, lease: uuid::Uuid) -> io::Result<()> {
        protocol::write(
            &mut self.0,
            &Envelope {
                version: VERSION,
                request: Request::Stop { lease },
            },
        )
        .await
    }
}
