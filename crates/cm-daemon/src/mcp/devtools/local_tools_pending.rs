use std::io;

use futures::StreamExt;
use futures::stream::FuturesUnordered;
use serde_json::{Value, json};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use super::local_tools::{Context, Fault};
use super::local_tools_protocol::Requests;
use super::protocol;

const MAX_PENDING: usize = 8;

#[derive(Default)]
pub(super) struct Pending {
    ids: Requests,
    operations: FuturesUnordered<JoinHandle<Value>>,
}

impl Pending {
    pub(super) fn is_empty(&self) -> bool {
        self.operations.is_empty()
    }

    pub(super) fn start(
        &mut self,
        message: &Value,
        context: Option<Context>,
        cancel: CancellationToken,
    ) -> io::Result<()> {
        if self.operations.len() >= MAX_PENDING {
            return Err(protocol::invalid());
        }
        let request = self.ids.accept(message)?;
        self.operations.push(tokio::spawn(async move {
            let result = match context {
                Some(context) => context.execute(request.command, &cancel).await,
                None => Err(Fault::UNAVAILABLE),
            };
            match result {
                Ok(result) => json!({"id":request.id,"result":result}),
                Err(error) => json!({"id":request.id,"error":error}),
            }
        }));
        Ok(())
    }

    pub(super) async fn next(&mut self) -> io::Result<Value> {
        self.operations
            .next()
            .await
            .ok_or_else(protocol::invalid)?
            .map_err(|_| io::Error::other("local service request could not be completed"))
    }
}
