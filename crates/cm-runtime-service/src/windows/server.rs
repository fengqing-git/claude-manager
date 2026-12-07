#![allow(unsafe_code)]

use std::collections::HashSet;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, IntoRawHandle};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use tokio::io::{AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use tokio::sync::{Semaphore, watch};
use tokio::task::JoinSet;
use uuid::Uuid;

use super::{InstalledRelease, Peer, permissions::Descriptor, process::Guest};
use crate::exit_drain::ExitDrain;
use crate::protocol::{self, Envelope, Event, Request};
use crate::startup_diagnostics::{
    READ_START_REQUEST, SEND_STARTED, StartupRejection, StartupStage,
};

type Accounts = Arc<Mutex<HashSet<(String, Uuid, &'static str)>>>;

pub(super) async fn serve(
    release: Arc<InstalledRelease>,
    mut stop: watch::Receiver<bool>,
) -> io::Result<()> {
    let accounts: Accounts = Arc::default();
    let slots = Arc::new(Semaphore::new(32));
    let mut sessions = JoinSet::new();
    let mut next = create_pipe(true)?;
    loop {
        tokio::select! {
            _ = stop.changed() => break,
            Some(_) = sessions.join_next(), if !sessions.is_empty() => {},
            connected = next.connect() => {
                connected?;
                let connected = next;
                next = create_pipe(false)?;
                let Ok(permit) = slots.clone().try_acquire_owned() else { continue; };
                let release = release.clone();
                let accounts = accounts.clone();
                let receiver = stop.clone();
                sessions.spawn(async move {
                    let _permit = permit;
                    // Invalid clients are disconnected; privileged errors never reach the client.
                    let _ = session(connected, release, accounts, receiver).await;
                });
            }
        }
    }
    drop(next);
    while sessions.join_next().await.is_some() {}
    Ok(())
}

fn create_pipe(first: bool) -> io::Result<NamedPipeServer> {
    let descriptor = Descriptor::parse("O:SYG:SYD:P(A;;GA;;;SY)(A;;GRGW;;;IU)")?;
    let mut attributes = descriptor.attributes();
    // SAFETY: attributes and its descriptor remain alive for CreateNamedPipe; no handles inherit.
    unsafe {
        ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .max_instances(40)
            .in_buffer_size(protocol::MAX_FRAME as u32)
            .out_buffer_size(protocol::MAX_FRAME as u32)
            .create_with_security_attributes_raw(
                protocol::PIPE,
                (&mut attributes as *mut windows_sys::Win32::Security::SECURITY_ATTRIBUTES).cast(),
            )
    }
}

async fn session(
    mut pipe: NamedPipeServer,
    release: Arc<InstalledRelease>,
    accounts: Accounts,
    mut stop: watch::Receiver<bool>,
) -> io::Result<()> {
    let mut rejection = StartupRejection::default();
    let started = async {
        let peer = Peer::client(pipe.as_raw_handle(), &release).at("authenticate client")?;
        let envelope: Envelope =
            tokio::time::timeout(Duration::from_secs(5), protocol::read(&mut pipe))
                .await
                .map_err(io::Error::other)
                .and_then(|result| result)
                .at(READ_START_REQUEST)?;
        if envelope.version != protocol::VERSION {
            return Err(invalid()).at("validate protocol version");
        }
        if matches!(envelope.request, Request::PrepareBrowser) {
            let event = match prepare_browser(&release).await {
                Ok(()) => Event::BrowserIsolated,
                Err(error) => {
                    super::diagnostics::startup_failure(&error);
                    Event::Rejected {
                        code: "browser_isolation_failed".to_owned(),
                    }
                }
            };
            send(&mut pipe, &event).await.at("send browser result")?;
            return Ok(None);
        }
        let (id, domain) = match &envelope.request {
            Request::StartLinux(request) => {
                request.validate().at("validate Linux start request")?;
                rejection.accept_linux();
                (request.account, "linux")
            }
            _ => return Err(invalid()).at("validate start request type"),
        };
        let account =
            Account::acquire(accounts, peer.sid.clone(), id, domain).at("acquire account lease")?;
        let lease = Uuid::new_v4();
        let release_copy = release.clone();
        let (mut guest, peer) = tokio::task::spawn_blocking(move || {
            let guest = match envelope.request {
                Request::StartLinux(request) => {
                    Guest::start_linux(&release_copy, &peer, &request).at("spawn Linux guest")?
                }
                _ => return Err(invalid()),
            };
            Ok::<_, io::Error>((guest, peer))
        })
        .await
        .map_err(io::Error::other)
        .at("join guest startup task")??;
        let stdin = guest.stdin.take().map(writer);
        let stdout = guest
            .stdout
            .take()
            .ok_or_else(invalid)
            .at("take guest stdout")?;
        let stderr = guest
            .stderr
            .take()
            .ok_or_else(invalid)
            .at("take guest stderr")?;
        let stdout = reader(stdout);
        let stderr = reader(stderr);
        rejection.before_started();
        send(
            &mut pipe,
            &Event::Started {
                lease,
                pid: guest.pid,
            },
        )
        .await
        .at(SEND_STARTED)?;
        if let Some(earlier) = guest.earlier_stderr.take() {
            let text = format!("cm: the start with kernel-irqchip=on exited first:\n{earlier}\n");
            send_output(&mut pipe, true, text.as_bytes(), None)
                .await
                .at("send earlier stderr")?;
        }
        Ok(Some((guest, peer, account, lease, stdin, stdout, stderr)))
    }
    .await;
    let (guest, peer, account, lease, mut stdin, mut stdout, mut stderr) = match started {
        Ok(Some(started)) => started,
        Ok(None) => return Ok(()),
        Err(error) => {
            super::diagnostics::startup_failure(&error);
            if let Some(code) = rejection.code(&error) {
                let _ = send(
                    &mut pipe,
                    &Event::Rejected {
                        code: code.to_owned(),
                    },
                )
                .await;
            }
            return Err(error);
        }
    };
    let (mut input, mut output) = tokio::io::split(pipe);
    let (commands, mut incoming) = tokio::sync::mpsc::channel(8);
    let command_reader = tokio::spawn(async move {
        loop {
            let frame = protocol::read::<Envelope>(&mut input).await;
            let failed = frame.is_err();
            if commands.send(frame).await.is_err() || failed {
                break;
            }
        }
    });
    let _reader = ReaderTask(command_reader);
    let mut stdout_buffer = [0u8; 8192];
    let mut stderr_buffer = [0u8; 8192];
    let mut stdout_closed = false;
    let mut stderr_closed = false;
    let mut drain = ExitDrain::default();
    let mut timer = tokio::time::interval(Duration::from_millis(100));
    let result = loop {
        if let Some(code) = drain.complete(stdout_closed, stderr_closed, Instant::now()) {
            send(&mut output, &Event::Exited { code }).await?;
            break Ok(());
        }
        let exited = drain.deadline().is_some();
        let deadline = drain
            .deadline()
            .map(tokio::time::Instant::from_std)
            .unwrap_or_else(tokio::time::Instant::now);
        tokio::select! {
            biased;
            _ = stop.changed() => break Ok(()),
            _ = tokio::time::sleep_until(deadline), if exited => {},
            _ = timer.tick(), if !exited => {
                if let Some(code) = guest.exit_code()? {
                    drain.observe(code, Instant::now());
                    continue;
                }
                if cm_platform::ProcessIdentity::of(peer.identity.pid)?.as_ref() != Some(&peer.identity)
                    || peer.parent.as_ref().is_none_or(|parent| cm_platform::ProcessIdentity::of(parent.pid).ok().flatten().as_ref() != Some(parent))
                { break Err(invalid()); }
            }
            command = incoming.recv(), if !exited => {
                let command = command.ok_or_else(invalid)??;
                if command.version != protocol::VERSION { break Err(invalid()); }
                match command.request {
                    Request::Stop { lease: requested } if requested == lease => break Ok(()),
                    Request::Inspect { lease: requested } if requested == lease => send(&mut output, &Event::Running { pid: guest.pid }).await?,
                    Request::Qmp { lease: requested, command, id } if requested == lease && id != 0 => {
                        let stdin = stdin.as_mut().ok_or_else(invalid)?;
                        let mut message = serde_json::to_vec(&command.message(id)).map_err(io::Error::other)?;
                        message.push(b'\n');
                        tokio::time::timeout(Duration::from_secs(5), stdin.write_all(&message)).await.map_err(io::Error::other)??;
                    }
                    _ => break Err(invalid()),
                }
            }
            size = stdout.read(&mut stdout_buffer), if !stdout_closed => {
                let size = size?;
                stdout_closed = size == 0;
                if size != 0 { send_output(&mut output, false, &stdout_buffer[..size], drain.deadline()).await?; }
            }
            size = stderr.read(&mut stderr_buffer), if !stderr_closed => {
                let size = size?;
                stderr_closed = size == 0;
                if size != 0 { send_output(&mut output, true, &stderr_buffer[..size], drain.deadline()).await?; }
            }
        }
    };
    guest.stop();
    drop(guest);
    drop(account);
    result
}

fn reader(pipe: std::io::PipeReader) -> tokio::fs::File {
    // SAFETY: PipeReader transfers its unique owned handle to File.
    let file = unsafe { std::fs::File::from_raw_handle(pipe.into_raw_handle()) };
    tokio::fs::File::from_std(file)
}
async fn send(stream: &mut (impl AsyncWrite + Unpin), event: &Event) -> io::Result<()> {
    tokio::time::timeout(Duration::from_secs(5), protocol::write(stream, event))
        .await
        .map_err(io::Error::other)?
}
async fn send_output(
    stream: &mut (impl AsyncWrite + Unpin),
    stderr: bool,
    bytes: &[u8],
    deadline: Option<Instant>,
) -> io::Result<()> {
    let event = Event::Output {
        stderr,
        base64: base64::engine::general_purpose::STANDARD.encode(bytes),
    };
    let output = send(stream, &event);
    if let Some(deadline) = deadline {
        tokio::time::timeout_at(tokio::time::Instant::from_std(deadline), output)
            .await
            .map_err(io::Error::other)?
    } else {
        output.await
    }
}
struct Account {
    accounts: Accounts,
    key: (String, Uuid, &'static str),
}
impl Account {
    fn acquire(
        accounts: Accounts,
        sid: String,
        id: Uuid,
        domain: &'static str,
    ) -> io::Result<Self> {
        let key = (sid, id, domain);
        if !accounts.lock().map_err(|_| invalid())?.insert(key.clone()) {
            return Err(invalid());
        }
        Ok(Self { accounts, key })
    }
}
impl Drop for Account {
    fn drop(&mut self) {
        if let Ok(mut accounts) = self.accounts.lock() {
            accounts.remove(&self.key);
        }
    }
}
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "runtime request rejected")
}

/// The program comes from the signed inventory, never from the request.
async fn prepare_browser(release: &InstalledRelease) -> io::Result<()> {
    let program = release.root.join(crate::manifest::BROWSER_PROGRAM);
    if !release.has_role(&program, crate::manifest::Role::Browser) {
        return Err(invalid());
    }
    tokio::task::spawn_blocking(move || super::firewall::browser::isolate(&program))
        .await
        .map_err(io::Error::other)?
}

struct ReaderTask(tokio::task::JoinHandle<()>);
impl Drop for ReaderTask {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn writer(pipe: std::io::PipeWriter) -> tokio::fs::File {
    // SAFETY: PipeWriter transfers its unique owned write handle to File.
    let file = unsafe { std::fs::File::from_raw_handle(pipe.into_raw_handle()) };
    tokio::fs::File::from_std(file)
}
