use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use cm_model::{BrowserLocalServiceTarget, InstanceId};
use cm_proto::ApiError;
use serde::Serialize;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use super::LocalServices;
use super::connect::{Access, CoreGate};
use super::policy::{Endpoint, lock};
use crate::instance::InstanceHandle;

const APPLY_LIMIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct PolicySnapshot {
    #[serde(rename = "local_revision")]
    pub(crate) revision: u32,
    #[serde(rename = "local_guest_ports")]
    pub(crate) guest_ports: Vec<u16>,
    #[serde(rename = "local_host_ports")]
    pub(crate) host_ports: Vec<u16>,
}

pub(crate) struct PolicyUpdate {
    pub(crate) snapshot: PolicySnapshot,
    pub(crate) applied: oneshot::Sender<bool>,
}

struct Registered {
    id: u64,
    updates: mpsc::Sender<PolicyUpdate>,
    stop: CancellationToken,
}

#[derive(Default)]
struct State {
    next: u64,
    registrations: HashMap<InstanceId, Registered>,
}

#[derive(Default)]
pub(super) struct CoreRegistry(Mutex<State>);

pub(crate) struct CoreRegistration {
    cores: Weak<CoreRegistry>,
    instance: InstanceId,
    id: u64,
}

impl Drop for CoreRegistration {
    fn drop(&mut self) {
        if let Some(cores) = self.cores.upgrade() {
            let mut state = lock(&cores.0);
            if state
                .registrations
                .get(&self.instance)
                .is_some_and(|core| core.id == self.id)
            {
                state.registrations.remove(&self.instance);
            }
        }
    }
}

pub(crate) struct PreparedCore {
    pub(crate) snapshot: PolicySnapshot,
    pub(crate) updates: mpsc::Receiver<PolicyUpdate>,
    pub(crate) registration: CoreRegistration,
    service: Arc<LocalServices>,
    instance: InstanceId,
    stop: CancellationToken,
}

impl PreparedCore {
    pub(crate) fn access(&self, guest: InstanceHandle) -> Access {
        Access::new(
            Arc::clone(&self.service),
            self.instance,
            guest,
            self.stop.clone(),
        )
    }
}

impl CoreRegistry {
    pub(super) async fn changed(
        &self,
        instance: InstanceId,
        snapshot: PolicySnapshot,
    ) -> Result<(), ApiError> {
        let pending = {
            let state = lock(&self.0);
            state
                .registrations
                .get(&instance)
                .map(|core| (core.updates.clone(), core.stop.clone(), snapshot))
        };
        let Some((updates, stop, snapshot)) = pending else {
            return Ok(());
        };
        let (applied, answer) = oneshot::channel();
        let update = async {
            updates
                .send(PolicyUpdate { snapshot, applied })
                .await
                .map_err(|_| ())?;
            match answer.await {
                Ok(true) => Ok(()),
                _ => Err(()),
            }
        };
        if !matches!(tokio::time::timeout(APPLY_LIMIT, update).await, Ok(Ok(()))) {
            stop.cancel();
            return Err(ApiError::internal(
                "the browser did not apply the local service permissions",
            ));
        }
        Ok(())
    }

    pub(super) fn cancel(&self, instance: InstanceId) {
        if let Some(core) = lock(&self.0).registrations.get(&instance) {
            core.stop.cancel();
        }
    }

    fn register(
        self: &Arc<Self>,
        instance: InstanceId,
        stop: CancellationToken,
    ) -> Result<(CoreRegistration, mpsc::Receiver<PolicyUpdate>), ApiError> {
        let mut state = lock(&self.0);
        if state
            .registrations
            .get(&instance)
            .is_some_and(|core| !core.stop.is_cancelled() && !core.updates.is_closed())
        {
            return Err(ApiError::internal(
                "the account already has a local service browser connection",
            ));
        }
        state.next = state
            .next
            .checked_add(1)
            .ok_or_else(|| ApiError::internal("the browser connection counter is exhausted"))?;
        let id = state.next;
        let (updates, receiver) = mpsc::channel(1);
        state
            .registrations
            .insert(instance, Registered { id, updates, stop });
        Ok((
            CoreRegistration {
                cores: Arc::downgrade(self),
                instance,
                id,
            },
            receiver,
        ))
    }
}

impl LocalServices {
    pub(crate) async fn prepare_core(
        self: &Arc<Self>,
        instance: InstanceId,
        gate: CoreGate,
        stop: CancellationToken,
    ) -> Result<Option<PreparedCore>, ApiError> {
        if !gate.verified() {
            return Ok(None);
        }
        let _mutation = self.mutation.lock().await;
        self.load(instance).await?;
        let snapshot = {
            let state = lock(&self.state);
            snapshot(state.revision(instance), state.endpoints(instance))
        };
        let (registration, updates) = self.cores.register(instance, stop.clone())?;
        Ok(Some(PreparedCore {
            snapshot,
            updates,
            registration,
            service: Arc::clone(self),
            instance,
            stop,
        }))
    }

    pub(super) async fn synchronize_core(&self, instance: InstanceId) -> Result<(), ApiError> {
        let snapshot = {
            let state = lock(&self.state);
            snapshot(state.revision(instance), state.endpoints(instance))
        };
        if let Err(error) = self.cores.changed(instance, snapshot).await {
            let revoked = lock(&self.state).forget(instance);
            for grant in revoked {
                let _ = grant.drain().await;
            }
            return Err(error);
        }
        Ok(())
    }
}

fn snapshot(revision: u32, endpoints: Vec<Endpoint>) -> PolicySnapshot {
    let mut result = PolicySnapshot {
        revision,
        guest_ports: Vec::new(),
        host_ports: Vec::new(),
    };
    for endpoint in endpoints {
        match endpoint.target {
            BrowserLocalServiceTarget::Guest => result.guest_ports.push(endpoint.port),
            BrowserLocalServiceTarget::Host => result.host_ports.push(endpoint.port),
        }
    }
    result.guest_ports.sort_unstable();
    result.host_ports.sort_unstable();
    result
}
