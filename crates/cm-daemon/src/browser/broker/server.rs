use std::sync::Arc;
use std::time::Duration;

use cm_model::InstanceId;
use cm_netstack::{NativeNetwork, NetStack};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{Mutex, Semaphore};
use tokio::task::JoinSet;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use super::super::local_services::Access;
use super::MAX_PENDING;
use super::registry::{Prepared, Registry};
use super::wire::{self, ErrorCode, Operation, Request, Response, Vocabulary, WireError};

const OPERATION_TIMEOUT: Duration = Duration::from_secs(30);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(5);

#[cfg(test)]
#[path = "counters.rs"]
pub(crate) mod test_counters;

pub(crate) struct EndpointReport {
    pub(crate) account: InstanceId,
    pub(crate) requests: u64,
}

struct SessionGuard(NativeNetwork);

impl Drop for SessionGuard {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

struct LocalGuard(Option<Access>);

impl Drop for LocalGuard {
    fn drop(&mut self) {
        if let Some(local) = &self.0 {
            local.cancel();
        }
    }
}

/// Serves inherited private handles; this never binds a host TCP listener.
pub(crate) async fn serve_endpoint<R, W>(
    account: InstanceId,
    reader: R,
    writer: W,
    stack: Arc<NetStack>,
    vocabulary: Vocabulary,
    stop: CancellationToken,
) -> Result<EndpointReport, WireError>
where
    R: AsyncRead + Unpin + Send,
    W: AsyncWrite + Unpin + Send + 'static,
{
    serve_endpoint_with_local(account, reader, writer, stack, None, vocabulary, stop).await
}

pub(crate) async fn serve_endpoint_with_local<R, W>(
    account: InstanceId,
    mut reader: R,
    writer: W,
    stack: Arc<NetStack>,
    local: Option<Access>,
    vocabulary: Vocabulary,
    stop: CancellationToken,
) -> Result<EndpointReport, WireError>
where
    R: AsyncRead + Unpin + Send,
    W: AsyncWrite + Unpin + Send + 'static,
{
    #[cfg(test)]
    let observation = test_counters::Endpoint::start(account);
    if local
        .as_ref()
        .is_some_and(|local| local.account() != account)
    {
        return Err(WireError::Invalid);
    }
    let local = LocalGuard(local);
    let network = SessionGuard(stack.native());
    let writer = Arc::new(Mutex::new(writer));
    let registry = Arc::new(Registry::new());
    let pending = Arc::new(Semaphore::new(MAX_PENDING));
    let cancelled = CancellationToken::new();
    let mut tasks = JoinSet::new();
    let mut last_id = 0;
    let mut last_connection = 0;
    let mut requests = 0u64;
    let outcome = loop {
        while let Some(result) = tasks.try_join_next() {
            if result.is_err() {
                cancelled.cancel();
            }
        }
        let frame = tokio::select! {
            biased;
            () = stop.cancelled() => break Ok(()),
            () = network.0.cancelled() => break Ok(()),
            () = cancelled.cancelled() => break Err(WireError::Invalid),
            frame = wire::read_frame(&mut reader) => frame,
        };
        let frame = match frame {
            Ok(Some(frame)) => {
                #[cfg(test)]
                observation.frame();
                frame
            }
            Ok(None) => break Ok(()),
            Err(error) => {
                #[cfg(test)]
                observation.invalid();
                break Err(error);
            }
        };
        let request = match serde_json::from_slice::<Request>(&frame) {
            Ok(request) => request,
            Err(_) => {
                #[cfg(test)]
                observation.invalid();
                break Err(WireError::Invalid);
            }
        };
        let id = request.id();
        if id <= last_id {
            #[cfg(test)]
            observation.invalid();
            let _ = emit(&writer, &Response::failure(id, ErrorCode::Invalid)).await;
            break Err(WireError::Invalid);
        }
        last_id = id;
        let operation = match request.validate() {
            Ok(operation) => operation,
            Err(error) => {
                #[cfg(test)]
                observation.invalid();
                let _ = emit(&writer, &Response::failure(id, ErrorCode::Invalid)).await;
                break Err(error);
            }
        };
        if let Operation::Connect { connection, .. } | Operation::LocalConnect { connection, .. } =
            &operation
        {
            if *connection <= last_connection {
                #[cfg(test)]
                observation.invalid();
                let _ = emit(&writer, &Response::failure(id, ErrorCode::Invalid)).await;
                break Err(WireError::Invalid);
            }
            last_connection = *connection;
        }
        #[cfg(test)]
        let mut observed_operation = observation.operation(&operation);
        requests = requests.saturating_add(1);
        let permit = match Arc::clone(&pending).try_acquire_owned() {
            Ok(permit) => permit,
            Err(_) => {
                #[cfg(test)]
                observed_operation.finish(Some(ErrorCode::Unavailable));
                if emit(&writer, &Response::failure(id, ErrorCode::Unavailable))
                    .await
                    .is_err()
                {
                    break Err(WireError::Invalid);
                }
                continue;
            }
        };
        let operation = match registry.prepare(operation) {
            Ok(operation) => operation,
            Err(code) => {
                #[cfg(test)]
                observed_operation.finish(Some(code));
                if emit(&writer, &Response::failure(id, code)).await.is_err() {
                    break Err(WireError::Invalid);
                }
                continue;
            }
        };
        let registry = Arc::clone(&registry);
        let network = network.0.clone();
        let writer = Arc::clone(&writer);
        let cancelled = cancelled.clone();
        let local = local.0.clone();
        tasks.spawn(async move {
            let _permit = permit;
            let connection = operation.connection_id();
            let waits_for_peer = matches!(operation, Prepared::Read { .. });
            let execute = registry.execute(operation, &network, local.as_ref());
            let result = if waits_for_peer {
                execute.await
            } else {
                match timeout(OPERATION_TIMEOUT, execute).await {
                    Ok(result) => result,
                    Err(_) => {
                        if let Some(connection) = connection {
                            registry.cancel_connection(connection);
                        }
                        Err(ErrorCode::Timeout)
                    }
                }
            };
            #[cfg(test)]
            observed_operation.finish(result.as_ref().err().copied());
            let response = match result {
                Ok(payload) => Response::success(id, payload),
                Err(code) => Response::failure(id, code.for_core(vocabulary)),
            };
            if emit(&writer, &response).await.is_err() {
                cancelled.cancel();
            }
        });
    };
    cancelled.cancel();
    network.0.cancel();
    if let Some(local) = &local.0 {
        local.cancel();
    }
    registry.close_all();
    tasks.abort_all();
    while tasks.join_next().await.is_some() {}
    network.0.close().await;
    if let Some(local) = &local.0 {
        local.close().await?;
    }
    outcome?;
    Ok(EndpointReport { account, requests })
}

async fn emit<W: AsyncWrite + Unpin>(
    writer: &Mutex<W>,
    response: &Response,
) -> Result<(), WireError> {
    timeout(RESPONSE_TIMEOUT, async {
        wire::write_frame(&mut *writer.lock().await, response).await
    })
    .await
    .map_err(|_| WireError::Invalid)?
}

#[cfg(test)]
mod tests;
