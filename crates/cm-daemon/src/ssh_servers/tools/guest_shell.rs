//! Commands in the account's Linux for transfers of paths outside its shared folders: the
//! daemon's own exec session there (`open_service`), never counted as activity. Linux is not
//! trusted, but these paths are its own.

use std::sync::Arc;

use async_trait::async_trait;
use tokio::sync::mpsc;

use crate::mcp::{GuestProcess, Launcher, ToGuest};

/// Input chunks queued for Linux; a full queue holds the transfer back.
const DEPTH: usize = 16;

pub(super) struct GuestShell {
    launcher: Arc<dyn Launcher>,
}

impl GuestShell {
    pub(super) fn new(launcher: Arc<dyn Launcher>) -> Self {
        Self { launcher }
    }
}

#[async_trait]
impl cm_ssh::Shell for GuestShell {
    async fn spawn(&self, command: &str) -> Result<cm_ssh::Process, cm_ssh::Error> {
        let argv = vec!["/bin/sh".to_owned(), "-c".to_owned(), command.to_owned()];
        let GuestProcess {
            input,
            output,
            close,
        } = self
            .launcher
            .spawn(argv)
            .await
            .map_err(|detail| cm_ssh::Error::Io(std::io::Error::other(detail)))?;
        let (commands, mut received) = mpsc::channel(DEPTH);
        tokio::spawn(async move {
            while let Some(command) = received.recv().await {
                match command {
                    cm_ssh::ProcessCommand::Data(bytes) => {
                        if input.send(ToGuest::Data(bytes)).await.is_err() {
                            return;
                        }
                    }
                    cm_ssh::ProcessCommand::Eof => {
                        let _ = input.send(ToGuest::Eof).await;
                    }
                    cm_ssh::ProcessCommand::Close => {
                        close.cancel();
                        return;
                    }
                    // Without a terminal or signals in Linux's exec sessions.
                    cm_ssh::ProcessCommand::Resize { .. } | cm_ssh::ProcessCommand::Signal(_) => {}
                }
            }
        });
        Ok(cm_ssh::Process {
            input: cm_ssh::ProcessInput::from_channel(commands),
            output,
        })
    }
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use cm_ssh::Shell;
    use futures::future::BoxFuture;
    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::mcp::GuestPipe;

    /// Plays a Linux program that echoes its input, then exits 0 at end of input.
    struct Echo;

    impl Launcher for Echo {
        fn launch(&self, _argv: Vec<String>) -> BoxFuture<'static, Result<GuestPipe, String>> {
            Box::pin(async { Err("unused".to_owned()) })
        }

        fn spawn(&self, argv: Vec<String>) -> BoxFuture<'static, Result<GuestProcess, String>> {
            assert_eq!(argv[..2], ["/bin/sh", "-c"]);
            let (input, mut inputs) = mpsc::channel(4);
            let (outputs, output) = mpsc::channel(4);
            tokio::spawn(async move {
                while let Some(ToGuest::Data(bytes)) = inputs.recv().await {
                    let _ = outputs.send(cm_ssh::ProcessEvent::Stdout(bytes)).await;
                }
                let _ = outputs
                    .send(cm_ssh::ProcessEvent::Exit(cm_ssh::Exit::Code(0)))
                    .await;
            });
            Box::pin(async move {
                Ok(GuestProcess {
                    input,
                    output,
                    close: CancellationToken::new(),
                })
            })
        }
    }

    #[tokio::test]
    async fn linux_programs_run_as_processes_for_transfers() {
        let shell = GuestShell::new(Arc::new(Echo));
        let mut process = shell.spawn("cat").await.unwrap();
        process
            .input
            .write(Bytes::from_static(b"tar stream"))
            .await
            .unwrap();
        process.input.eof().await.unwrap();
        assert_eq!(
            process.output.recv().await,
            Some(cm_ssh::ProcessEvent::Stdout(Bytes::from_static(
                b"tar stream"
            )))
        );
        assert_eq!(
            process.output.recv().await,
            Some(cm_ssh::ProcessEvent::Exit(cm_ssh::Exit::Code(0)))
        );
    }
}
