use std::fs::File;
use std::future::Future;

use async_trait::async_trait;
use tokio::sync::{mpsc, oneshot, watch};

#[cfg(any(windows, test))]
use super::ManagementBridge;
#[cfg(any(windows, test))]
use crate::{GuestStream, LaunchedVm, NicTransport, VmEvent, VmSpec};
use crate::{VmControl, VmError, VmUsage};

#[cfg(any(windows, test))]
pub(super) struct Process {
    pub control: Box<dyn VmControl>,
    pub ethernet: NicTransport,
    pub management: GuestStream,
    pub events: mpsc::Receiver<VmEvent>,
}

pub(super) enum Request {
    Start(oneshot::Sender<Result<(), VmError>>),
    Stop(oneshot::Sender<Result<(), VmError>>),
    Force(oneshot::Sender<Result<(), VmError>>),
    Usage(oneshot::Sender<Result<VmUsage, VmError>>),
}

struct Control {
    requests: mpsc::Sender<Request>,
    finished: watch::Receiver<bool>,
}

pub(super) fn channel() -> (
    Box<dyn VmControl>,
    mpsc::Receiver<Request>,
    watch::Sender<bool>,
) {
    let (requests, receive) = mpsc::channel(8);
    let (finished, completion) = watch::channel(false);
    (
        Box::new(Control {
            requests,
            finished: completion,
        }),
        receive,
        finished,
    )
}

#[async_trait]
impl VmControl for Control {
    async fn start(&self) -> Result<(), VmError> {
        self.call(Request::Start).await
    }

    async fn request_stop(&self) -> Result<(), VmError> {
        self.call(Request::Stop).await
    }

    async fn force_stop(&self) -> Result<(), VmError> {
        let result = match self.call(Request::Force).await {
            Err(VmError::ChannelClosed) => Ok(()),
            result => result,
        };
        let mut finished = self.finished.clone();
        while !*finished.borrow_and_update() {
            finished
                .changed()
                .await
                .map_err(|_| VmError::ChannelClosed)?;
        }
        result
    }

    async fn usage(&self) -> Result<VmUsage, VmError> {
        self.call(Request::Usage).await
    }
}

impl Control {
    async fn call<T>(
        &self,
        request: impl FnOnce(oneshot::Sender<Result<T, VmError>>) -> Request,
    ) -> Result<T, VmError> {
        let (send, receive) = oneshot::channel();
        self.requests
            .send(request(send))
            .await
            .map_err(|_| VmError::ChannelClosed)?;
        receive.await.map_err(|_| VmError::ChannelClosed)?
    }
}

pub(super) async fn run_held(
    runner: impl Future<Output = ()>,
    holds: Vec<File>,
    finished: watch::Sender<bool>,
) {
    runner.await;
    drop(holds);
    finished.send_replace(true);
}

#[cfg(any(windows, test))]
pub(super) async fn finish_launch(
    bridge: &dyn ManagementBridge,
    spec: &VmSpec,
    process: Process,
) -> Result<LaunchedVm, VmError> {
    let attached = async {
        let services = bridge.attach(spec, process.management).await?;
        services.shares.apply(&spec.shares).await?;
        Ok::<_, VmError>(services)
    }
    .await;
    let services = match attached {
        Ok(services) => services,
        Err(error) => {
            process.control.force_stop().await?;
            return Err(error);
        }
    };
    Ok(LaunchedVm {
        control: process.control,
        nic_fds: vec![process.ethernet],
        guest: services.guest,
        shares: services.shares,
        events: process.events,
    })
}

#[cfg(test)]
#[path = "lifecycle_tests.rs"]
mod tests;
