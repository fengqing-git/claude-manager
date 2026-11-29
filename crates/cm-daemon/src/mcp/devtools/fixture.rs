//! Isolated real-core acceptance only. No simulated CDP responses or installed account state.

use super::*;
use bytes::Bytes;
use serde_json::Value;
use tokio::sync::mpsc;
use tokio::time::{Duration, timeout};

use crate::browser::devtools::Hub;
use crate::children::ChildRegistry;
use crate::mcp::host_process::HostProcess;
use crate::mcp::pipe::{GuestPipe, ToGuest};

pub(crate) struct FixtureMcp {
    requests: Option<mpsc::Sender<Bytes>>,
    responses: mpsc::Receiver<ToGuest>,
    process: Option<HostProcess>,
    task: Option<tokio::task::JoinHandle<io::Result<()>>>,
    cancel: CancellationToken,
    next: u64,
}

impl FixtureMcp {
    pub(crate) async fn spawn(
        runtime: &Path,
        state: &Path,
        instance: InstanceId,
        hub: Arc<Hub>,
    ) -> io::Result<Self> {
        let runtime = runtime.to_owned();
        let state = state.to_owned();
        let children = ChildRegistry::new(state.join("node-children"));
        let service = Service::new(state);
        let (launch, roots) = tokio::task::spawn_blocking({
            let service = Arc::clone(&service);
            move || {
                let environment = Environment::from_pairs(
                    ["SystemRoot", "WINDIR", "SystemDrive", "COMSPEC", "PATHEXT"]
                        .into_iter()
                        .filter_map(|name| {
                            std::env::var(name).ok().map(|value| (name.into(), value))
                        }),
                );
                service.launch_bundle(
                    instance,
                    &[],
                    &environment,
                    bundle::Bundle::load(&runtime, None)?,
                )
            }
        })
        .await
        .map_err(io::Error::other)??;
        let connection = hub.connect().await?;
        let access = Access::new(service, instance, roots).with_browser(hub);
        let (process, stdin, stdout) = HostProcess::start(&launch, &children)?;
        let (input, responses) = mpsc::channel(16);
        let (requests, output) = mpsc::channel(16);
        let cancel = CancellationToken::new();
        let task = tokio::spawn({
            let cancel = cancel.clone();
            async move {
                super::proxy::carry(
                    access,
                    GuestPipe { input, output },
                    stdout,
                    stdin,
                    &cancel,
                    Some(connection),
                )
                .await
            }
        });
        Ok(Self {
            requests: Some(requests),
            responses,
            process: Some(process),
            task: Some(task),
            cancel,
            next: 0,
        })
    }

    pub(crate) async fn notify(&self, message: Value) -> io::Result<()> {
        let mut bytes = serde_json::to_vec(&message)?;
        bytes.push(b'\n');
        let requests = self.requests.as_ref().ok_or(io::ErrorKind::BrokenPipe)?;
        timeout(Duration::from_secs(10), requests.send(Bytes::from(bytes)))
            .await
            .map_err(io::Error::other)?
            .map_err(|_| io::ErrorKind::BrokenPipe.into())
    }

    pub(crate) async fn request(&mut self, mut message: Value) -> io::Result<Value> {
        self.next += 1;
        message["id"] = self.next.into();
        self.notify(message).await?;
        timeout(Duration::from_secs(45), async {
            while let Some(ToGuest::Data(bytes)) = self.responses.recv().await {
                let message: Value = serde_json::from_slice(&bytes)?;
                if message["id"] == self.next {
                    return Ok(message);
                }
            }
            Err(io::ErrorKind::UnexpectedEof.into())
        })
        .await
        .map_err(io::Error::other)?
    }

    pub(crate) async fn eof(mut self) -> io::Result<()> {
        drop(self.requests.take());
        self.wait().await?;
        if let Some(process) = self.process.take() {
            process.finish_verified().await?;
        }
        Ok(())
    }

    pub(crate) async fn disconnect(mut self) -> io::Result<()> {
        self.cancel.cancel();
        self.wait().await?;
        if let Some(process) = self.process.take() {
            process.stop().await;
        }
        Ok(())
    }

    async fn wait(&mut self) -> io::Result<()> {
        let task = self.task.take().ok_or(io::ErrorKind::BrokenPipe)?;
        timeout(Duration::from_secs(15), task)
            .await
            .map_err(io::Error::other)?
            .map_err(io::Error::other)?
    }
}

impl Drop for FixtureMcp {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}
