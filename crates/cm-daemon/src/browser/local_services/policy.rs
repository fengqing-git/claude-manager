use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use cm_model::{BrowserLocalServiceTarget, InstanceId};
use cm_proto::ApiError;
use cm_store::BrowserLocalServiceRecord;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;
use tokio_util::task::task_tracker::TaskTrackerToken;

const MAX_CONNECTIONS_PER_RULE: usize = 16;
const DRAIN_LIMIT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Endpoint {
    pub(crate) target: BrowserLocalServiceTarget,
    pub(crate) port: u16,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Source {
    BrowserNavigation,
    BackgroundWorker {
        initiator: Endpoint,
    },
    Local {
        initiator: Endpoint,
        top_frame: Endpoint,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Key {
    pub(super) instance: InstanceId,
    pub(super) endpoint: Endpoint,
}

pub(super) struct Grant {
    cancel: CancellationToken,
    tasks: TaskTracker,
    slots: Arc<Semaphore>,
}

impl Grant {
    fn new(stop: &CancellationToken) -> Arc<Self> {
        Arc::new(Self {
            cancel: stop.child_token(),
            tasks: TaskTracker::new(),
            slots: Arc::new(Semaphore::new(MAX_CONNECTIONS_PER_RULE)),
        })
    }

    pub(super) fn cancel(&self) {
        self.cancel.cancel();
        self.tasks.close();
    }

    pub(super) async fn drain(&self) -> Result<(), ApiError> {
        tokio::time::timeout(DRAIN_LIMIT, self.tasks.wait())
            .await
            .map_err(|_| ApiError::internal("the local service connections did not close"))
    }
}

pub(super) struct Lease {
    pub(super) cancel: CancellationToken,
    _permit: OwnedSemaphorePermit,
    _task: TaskTrackerToken,
}

#[derive(Default)]
pub(super) struct State {
    loaded: HashSet<InstanceId>,
    grants: HashMap<Key, Arc<Grant>>,
    revisions: HashMap<InstanceId, u32>,
}

impl State {
    pub(super) fn revision(&self, instance: InstanceId) -> u32 {
        self.revisions.get(&instance).copied().unwrap_or(1)
    }

    pub(super) fn rotate(
        &mut self,
        instance: InstanceId,
        stop: &CancellationToken,
    ) -> Result<Vec<Arc<Grant>>, ApiError> {
        let next = self
            .revision(instance)
            .checked_add(1)
            .filter(|value| *value <= i32::MAX as u32);
        let Some(next) = next else {
            for (key, grant) in &self.grants {
                if key.instance == instance {
                    grant.cancel();
                }
            }
            return Err(ApiError::internal(
                "the local service policy generation is exhausted",
            ));
        };
        self.revisions.insert(instance, next);
        Ok(self
            .grants
            .iter_mut()
            .filter(|(key, _)| key.instance == instance)
            .map(|(_, grant)| {
                grant.cancel();
                std::mem::replace(grant, Grant::new(stop))
            })
            .collect())
    }

    pub(super) fn endpoints(&self, instance: InstanceId) -> Vec<Endpoint> {
        self.grants
            .iter()
            .filter(|(key, grant)| key.instance == instance && !grant.cancel.is_cancelled())
            .map(|(key, _)| key.endpoint)
            .collect()
    }
    pub(super) fn loaded(&self, instance: InstanceId) -> bool {
        self.loaded.contains(&instance)
    }

    pub(super) fn load(
        &mut self,
        instance: InstanceId,
        records: &[BrowserLocalServiceRecord],
        stop: &CancellationToken,
    ) {
        if self.loaded.insert(instance) {
            for record in records.iter().filter(|record| record.enabled) {
                self.enable(
                    Key {
                        instance,
                        endpoint: Endpoint {
                            target: record.target,
                            port: record.port,
                        },
                    },
                    stop,
                );
            }
        }
    }

    pub(super) fn enable(&mut self, key: Key, stop: &CancellationToken) {
        if key.endpoint.port != 0 {
            self.grants.entry(key).or_insert_with(|| Grant::new(stop));
        }
    }

    pub(super) fn revoke(&mut self, key: Key) -> Option<Arc<Grant>> {
        let grant = self.grants.remove(&key)?;
        grant.cancel();
        Some(grant)
    }

    pub(super) fn forget(&mut self, instance: InstanceId) -> Vec<Arc<Grant>> {
        self.loaded.remove(&instance);
        let keys: Vec<_> = self
            .grants
            .keys()
            .filter(|key| key.instance == instance)
            .copied()
            .collect();
        keys.into_iter()
            .filter_map(|key| self.revoke(key))
            .collect()
    }

    pub(super) fn allows(&self, instance: InstanceId, endpoint: Endpoint) -> bool {
        endpoint.port != 0
            && self
                .grants
                .get(&Key { instance, endpoint })
                .is_some_and(|grant| !grant.cancel.is_cancelled())
    }

    pub(super) fn authorize(
        &self,
        instance: InstanceId,
        destination: Endpoint,
        source: Source,
    ) -> bool {
        self.allows(instance, destination)
            && match source {
                Source::BrowserNavigation => true,
                Source::BackgroundWorker { initiator } => self.allows(instance, initiator),
                Source::Local {
                    initiator,
                    top_frame,
                } => self.allows(instance, initiator) && self.allows(instance, top_frame),
            }
    }

    pub(super) fn lease(&self, key: Key) -> std::io::Result<Lease> {
        let refused = || {
            std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "the local service is not permitted",
            )
        };
        let grant = self
            .grants
            .get(&key)
            .filter(|grant| !grant.cancel.is_cancelled())
            .ok_or_else(refused)?;
        let permit = Arc::clone(&grant.slots).try_acquire_owned().map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                "the local service connection limit was reached",
            )
        })?;
        Ok(Lease {
            cancel: grant.cancel.child_token(),
            _permit: permit,
            _task: grant.tasks.token(),
        })
    }
}

pub(super) fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
