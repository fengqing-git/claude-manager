mod connect;
mod control;
mod core;
pub(crate) mod handlers;
mod policy;
#[cfg(test)]
mod tests;

use std::io;
use std::sync::{Arc, Mutex};

use cm_model::BrowserLocalServiceTarget;
use cm_model::InstanceId;
use cm_proto::ApiError;
use cm_store::BrowserLocalServiceRecord;
use tokio_util::sync::CancellationToken;

use crate::instance::InstanceHandle;
use crate::store_handle::StoreHandle;

pub(crate) use connect::{Access, BoxStream, CoreGate};
pub(crate) use control::{Control as PolicyControl, read_frames as read_control_frames};
pub(crate) use core::{PolicySnapshot, PreparedCore};
pub(crate) use policy::{Endpoint, Source};
use policy::{Key, State, lock};

pub(crate) struct LocalServices {
    store: StoreHandle,
    state: Mutex<State>,
    mutation: tokio::sync::Mutex<()>,
    stop: CancellationToken,
    cores: Arc<core::CoreRegistry>,
}

#[derive(Clone)]
pub(crate) struct LocalLaunch {
    pub(crate) service: Arc<LocalServices>,
    pub(crate) guest: InstanceHandle,
}

impl LocalServices {
    pub(crate) fn new(store: StoreHandle, stop: CancellationToken) -> Arc<Self> {
        Arc::new(Self {
            store,
            state: Mutex::default(),
            mutation: tokio::sync::Mutex::new(()),
            stop,
            cores: Arc::default(),
        })
    }

    pub(crate) async fn list(
        &self,
        instance: InstanceId,
    ) -> Result<Vec<BrowserLocalServiceRecord>, ApiError> {
        self.store
            .call(move |store| store.browser_local_services(instance))
            .await
    }

    async fn load(&self, instance: InstanceId) -> Result<(), ApiError> {
        if !lock(&self.state).loaded(instance) {
            let records = self.list(instance).await?;
            lock(&self.state).load(instance, &records, &self.stop);
        }
        Ok(())
    }

    pub(crate) async fn set(&self, record: BrowserLocalServiceRecord) -> Result<(), ApiError> {
        valid_port(record.port)?;
        let _mutation = self.mutation.lock().await;
        self.load(record.instance).await?;
        let key = Key {
            instance: record.instance,
            endpoint: Endpoint {
                target: record.target,
                port: record.port,
            },
        };
        let active = record.enabled;
        let revoked = self.rotate(record.instance, (!active).then_some(key))?;
        let outcome = self
            .store
            .call(move |store| store.set_browser_local_service(&record))
            .await;
        self.drain(key.instance, revoked).await?;
        if let Err(error) = outcome {
            self.synchronize_core(key.instance).await?;
            return Err(error);
        }
        if active {
            lock(&self.state).enable(key, &self.stop);
        }
        self.synchronize_core(key.instance).await
    }

    pub(crate) async fn remove(
        &self,
        instance: InstanceId,
        target: BrowserLocalServiceTarget,
        port: u16,
    ) -> Result<(), ApiError> {
        valid_port(port)?;
        let _mutation = self.mutation.lock().await;
        self.load(instance).await?;
        let revoked = self.rotate(
            instance,
            Some(Key {
                instance,
                endpoint: Endpoint { target, port },
            }),
        )?;
        let outcome = self
            .store
            .call(move |store| store.remove_browser_local_service(instance, target, port))
            .await;
        self.drain(instance, revoked).await?;
        self.synchronize_core(instance).await?;
        outcome
    }

    /// Deletion and restore must invalidate cached rules before reusing an account ID.
    pub(crate) async fn forget(&self, instance: InstanceId) -> Result<(), ApiError> {
        self.forget_many(&[instance]).await
    }

    pub(crate) async fn forget_many(&self, instances: &[InstanceId]) -> Result<(), ApiError> {
        let _mutation = self.mutation.lock().await;
        let mut failure = None;
        let revoked: Vec<_> = {
            let mut state = lock(&self.state);
            instances
                .iter()
                .flat_map(|instance| {
                    self.cores.cancel(*instance);
                    let mut revoked = match state.rotate(*instance, &self.stop) {
                        Ok(grants) => grants,
                        Err(error) => {
                            failure.get_or_insert(error);
                            Vec::new()
                        }
                    };
                    revoked.extend(state.forget(*instance));
                    revoked
                })
                .collect()
        };
        for grant in revoked {
            if let Err(error) = grant.drain().await {
                failure.get_or_insert(error);
            }
        }
        failure.map_or(Ok(()), Err)
    }

    fn rotate(
        &self,
        instance: InstanceId,
        revoked: Option<Key>,
    ) -> Result<Vec<Arc<policy::Grant>>, ApiError> {
        let mut state = lock(&self.state);
        let mut grants = state.rotate(instance, &self.stop).inspect_err(|_| {
            self.cores.cancel(instance);
        })?;
        if let Some(key) = revoked
            && let Some(grant) = state.revoke(key)
        {
            grants.push(grant);
        }
        Ok(grants)
    }

    async fn drain(
        &self,
        instance: InstanceId,
        grants: Vec<Arc<policy::Grant>>,
    ) -> Result<(), ApiError> {
        for grant in grants {
            if let Err(error) = grant.drain().await {
                self.cores.cancel(instance);
                lock(&self.state).forget(instance);
                return Err(error);
            }
        }
        Ok(())
    }

    fn authorize(
        &self,
        instance: InstanceId,
        destination: Endpoint,
        source: Source,
    ) -> io::Result<()> {
        if self.stop.is_cancelled() || !lock(&self.state).authorize(instance, destination, source) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the local service request is not permitted",
            ));
        }
        Ok(())
    }
}

fn valid_port(port: u16) -> Result<(), ApiError> {
    if port == 0 {
        return Err(ApiError::invalid_request(
            "local service ports must be between 1 and 65535",
        ));
    }
    Ok(())
}
