//! Programs "in Linux" run on this computer instead, for tests: the screenshots of Claude's
//! reports and the transfers of the `ssh` tools are read by real programs this way.

use bytes::Bytes;
#[cfg(all(feature = "fake", unix))]
use futures::future::BoxFuture;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[cfg(all(feature = "fake", unix))]
use super::{GuestPipe, Launcher};
use super::{GuestProcess, ToGuest};

/// Runs every program on this computer, from `/`.
#[cfg(all(feature = "fake", unix))]
pub(crate) struct HostLinux;

#[cfg(all(feature = "fake", unix))]
impl Launcher for HostLinux {
    fn launch(&self, _argv: Vec<String>) -> BoxFuture<'static, Result<GuestPipe, String>> {
        Box::pin(async { Err("this stand-in for Linux has no bridge programs".to_owned()) })
    }

    fn spawn(&self, argv: Vec<String>) -> BoxFuture<'static, Result<GuestProcess, String>> {
        Box::pin(async move { host_process(&argv) })
    }
}

pub(crate) fn host_process(argv: &[String]) -> Result<GuestProcess, String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut command = tokio::process::Command::new(&argv[0]);
    command
        .args(&argv[1..])
        .current_dir("/")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let mut child = cm_platform::spawn_child(&mut command).map_err(|error| error.to_string())?;
    let (Some(mut stdin), Some(mut stdout), Some(mut stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        return Err("the program's pipes are missing".to_owned());
    };
    let (input, mut inputs) = mpsc::channel(16);
    let (events, output) = mpsc::channel(16);
    let close = CancellationToken::new();
    tokio::spawn(async move {
        while let Some(ToGuest::Data(bytes)) = inputs.recv().await {
            if stdin.write_all(&bytes).await.is_err() {
                return;
            }
        }
    });
    let errors = events.clone();
    let reading_errors = tokio::spawn(async move {
        let mut buffer = vec![0; 64 * 1024];
        while let Ok(count @ 1..) = stderr.read(&mut buffer).await {
            let chunk = Bytes::copy_from_slice(&buffer[..count]);
            if errors
                .send(cm_ssh::ProcessEvent::Stderr(chunk))
                .await
                .is_err()
            {
                return;
            }
        }
    });
    let closing = close.clone();
    tokio::spawn(async move {
        let mut buffer = vec![0; 64 * 1024];
        loop {
            tokio::select! {
                () = closing.cancelled() => return,
                read = stdout.read(&mut buffer) => match read {
                    Ok(count @ 1..) => {
                        let chunk = Bytes::copy_from_slice(&buffer[..count]);
                        if events.send(cm_ssh::ProcessEvent::Stdout(chunk)).await.is_err() {
                            return;
                        }
                    }
                    _ => break,
                },
            }
        }
        let _ = reading_errors.await;
        let exit = match child.wait().await {
            Ok(status) => status.code().map_or(cm_ssh::Exit::Unknown, |code| {
                cm_ssh::Exit::Code(u32::try_from(code).unwrap_or(255))
            }),
            Err(_) => cm_ssh::Exit::Unknown,
        };
        let _ = events.send(cm_ssh::ProcessEvent::Exit(exit)).await;
    });
    Ok(GuestProcess {
        input,
        output,
        close,
    })
}
