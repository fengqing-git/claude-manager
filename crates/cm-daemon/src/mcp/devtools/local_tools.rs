use std::sync::{Arc, Weak};

use cm_model::InstanceId;
use cm_proto::{ApiError, BrowserLocalService, ErrorCode};
use cm_store::BrowserLocalServiceRecord;
use serde::Serialize;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::local_tools_protocol::Command;
use super::{ID, Service};
use crate::browser::local_services::LocalServices;
use crate::mcp::McpHost;
use crate::store_handle::StoreHandle;

#[derive(Clone)]
pub(super) struct Context {
    instance: InstanceId,
    store: StoreHandle,
    mcp: Arc<McpHost>,
    services: Arc<LocalServices>,
    update: Arc<tokio::sync::Mutex<()>>,
    shutdown: CancellationToken,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(super) struct Fault {
    pub(super) code: &'static str,
    pub(super) message: &'static str,
}

impl Fault {
    pub(super) const UNAVAILABLE: Self = Self {
        code: "unavailable",
        message: "Local service settings are unavailable. Try again later.",
    };
    const CANCELLED: Self = Self {
        code: "cancelled",
        message: "The local service request was cancelled.",
    };
    const CHROME_DISABLED: Self = Self {
        code: "permission_denied",
        message: "Enable Chrome DevTools for this account before managing local services.",
    };

    fn api(error: ApiError) -> Self {
        match error.code {
            ErrorCode::InvalidRequest | ErrorCode::InvalidPort => Self {
                code: "invalid_request",
                message: "The local service settings could not be changed. Check the rule and limit.",
            },
            ErrorCode::Cancelled => Self::CANCELLED,
            _ => Self::UNAVAILABLE,
        }
    }
}

impl Service {
    pub(super) fn local_context(&self, instance: InstanceId) -> Option<Context> {
        let daemon = self.daemon.get().and_then(Weak::upgrade)?;
        Some(Context {
            instance,
            store: daemon.store.clone(),
            mcp: Arc::clone(&daemon.mcp),
            services: Arc::clone(&daemon.local_services),
            update: daemon.instance_update_lock(instance),
            shutdown: daemon.shutdown.clone(),
        })
    }
}

impl Context {
    pub(super) async fn execute(
        &self,
        command: Command,
        cancel: &CancellationToken,
    ) -> Result<Value, Fault> {
        let waiting = async {
            // Account lifecycle locks precede MCP permission and policy mutation locks.
            let update = self.update.lock().await;
            let mcp = self.mcp.mutation().await;
            (update, mcp)
        };
        let (_update, _mcp) = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(Fault::CANCELLED),
            () = self.shutdown.cancelled() => return Err(Fault::CANCELLED),
            result = waiting => result,
        };
        let instance = self.instance;
        // A cancelled SQLite call still runs on its blocking worker. Keep the permission
        // lock until it actually returns, so repeated cancellations cannot queue more reads.
        let (exists, chrome) = self
            .store
            .call(move |store| {
                let exists = store.instance(instance)?.is_some();
                let chrome = store
                    .mcp_enabled()?
                    .iter()
                    .any(|entry| entry.instance == instance && entry.server == ID);
                Ok((exists, chrome))
            })
            .await
            .map_err(Fault::api)?;
        if cancel.is_cancelled() || self.shutdown.is_cancelled() {
            return Err(Fault::CANCELLED);
        }
        if !exists {
            return Err(Fault::UNAVAILABLE);
        }
        if !chrome {
            return Err(Fault::CHROME_DISABLED);
        }
        // Once a write starts, keep its locks through the existing policy ACK and drain.
        // Dropping a client cannot interrupt a database write halfway through its commit.
        match command {
            Command::List => {
                let services: Vec<_> = self
                    .services
                    .list(self.instance)
                    .await
                    .map_err(Fault::api)?
                    .into_iter()
                    .map(view)
                    .collect();
                Ok(json!({"services":services}))
            }
            Command::Set {
                target,
                port,
                enabled,
            } => {
                let record = BrowserLocalServiceRecord {
                    instance: self.instance,
                    target,
                    port,
                    enabled,
                };
                self.services
                    .set(record.clone())
                    .await
                    .map_err(Fault::api)?;
                Ok(json!(view(record)))
            }
            Command::Remove { target, port } => {
                self.services
                    .remove(self.instance, target, port)
                    .await
                    .map_err(Fault::api)?;
                Ok(json!({"removed":true}))
            }
        }
    }
}

fn view(record: BrowserLocalServiceRecord) -> BrowserLocalService {
    BrowserLocalService {
        instance_id: record.instance,
        target: record.target,
        port: record.port,
        enabled: record.enabled,
        url: format!("http://{}:{}", record.target.hostname(), record.port),
    }
}

#[cfg(test)]
#[path = "local_tools_tests.rs"]
pub(super) mod tests;
