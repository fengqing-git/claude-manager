//! Opt-in observations for an explicitly owned test account; never built in production.

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::sync::{Arc, Mutex, OnceLock, Weak};

use cm_model::{BrowserLocalServiceTarget, InstanceId};
use serde::Serialize;

use super::super::wire::{ErrorCode, Operation};

const MAX_ACCOUNTS: usize = 8;
static REGISTRY: OnceLock<Mutex<HashMap<InstanceId, Weak<State>>>> = OnceLock::new();

#[derive(Clone, Default, Serialize)]
pub(crate) struct OperationCounts {
    pub(crate) entered: u64,
    pub(crate) completed: u64,
    pub(crate) cancelled: u64,
    pub(crate) ok: u64,
    pub(crate) errors: BTreeMap<&'static str, u64>,
}

#[derive(Clone, Default, Serialize)]
pub(crate) struct Snapshot {
    pub(crate) endpoints_started: u64,
    pub(crate) endpoints_closed: u64,
    pub(crate) frames_complete: u64,
    pub(crate) frames_invalid: u64,
    pub(crate) operations: BTreeMap<&'static str, OperationCounts>,
    pub(crate) connection_routes: BTreeMap<&'static str, OperationCounts>,
}

#[derive(Default)]
struct State(Mutex<Snapshot>);

fn registry() -> &'static Mutex<HashMap<InstanceId, Weak<State>>> {
    REGISTRY.get_or_init(Mutex::default)
}

fn update(state: &Option<Arc<State>>, apply: impl FnOnce(&mut Snapshot)) {
    if let Some(state) = state {
        apply(&mut state.0.lock().unwrap_or_else(|error| error.into_inner()));
    }
}

fn counts(
    snapshot: &mut Snapshot,
    name: &'static str,
    route: Option<&'static str>,
    apply: impl Fn(&mut OperationCounts),
) {
    apply(snapshot.operations.entry(name).or_default());
    if let Some(route) = route {
        apply(snapshot.connection_routes.entry(route).or_default());
    }
}

fn connection_route(operation: &Operation) -> Option<&'static str> {
    match operation {
        Operation::Connect { ip, .. } => Some(if ip.is_loopback() {
            "ordinary_loopback"
        } else {
            "ordinary_nonloopback"
        }),
        Operation::LocalConnect { destination, .. } => Some(match destination.target {
            BrowserLocalServiceTarget::Guest => "local_guest",
            BrowserLocalServiceTarget::Host => "local_host",
        }),
        _ => None,
    }
}

pub(crate) struct Observation {
    account: InstanceId,
    state: Arc<State>,
}

pub(crate) fn observe(account: InstanceId) -> io::Result<Observation> {
    let mut entries = registry()
        .lock()
        .map_err(|_| io::Error::other("test counter registry poisoned"))?;
    entries.retain(|_, state| state.strong_count() != 0);
    if entries.contains_key(&account) || entries.len() >= MAX_ACCOUNTS {
        return Err(io::Error::other(
            "test account counter already exists or limit reached",
        ));
    }
    let state = Arc::new(State::default());
    entries.insert(account, Arc::downgrade(&state));
    Ok(Observation { account, state })
}

impl Observation {
    pub(crate) fn snapshot(&self) -> Snapshot {
        self.state
            .0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }
}

impl Drop for Observation {
    fn drop(&mut self) {
        let mut entries = registry().lock().unwrap_or_else(|error| error.into_inner());
        if entries
            .get(&self.account)
            .is_some_and(|state| state.ptr_eq(&Arc::downgrade(&self.state)))
        {
            entries.remove(&self.account);
        }
    }
}

pub(super) struct Endpoint {
    state: Option<Arc<State>>,
}

impl Endpoint {
    pub(super) fn start(account: InstanceId) -> Self {
        let state = registry()
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&account)
            .and_then(Weak::upgrade);
        update(&state, |snapshot| {
            snapshot.endpoints_started = snapshot.endpoints_started.saturating_add(1)
        });
        Self { state }
    }

    pub(super) fn frame(&self) {
        update(&self.state, |snapshot| {
            snapshot.frames_complete = snapshot.frames_complete.saturating_add(1)
        });
    }

    pub(super) fn invalid(&self) {
        update(&self.state, |snapshot| {
            snapshot.frames_invalid = snapshot.frames_invalid.saturating_add(1)
        });
    }

    pub(super) fn operation(&self, operation: &Operation) -> OperationGuard {
        let name = match operation {
            Operation::Resolve(_) => "resolve",
            Operation::Connect { .. } => "connect",
            Operation::LocalCheck { .. } => "local_check",
            Operation::LocalConnect { .. } => "local_connect",
            Operation::Read { .. } => "read",
            Operation::Write { .. } => "write",
            Operation::Close(_) => "close",
        };
        let route = connection_route(operation);
        update(&self.state, |snapshot| {
            counts(snapshot, name, route, |entry| {
                entry.entered = entry.entered.saturating_add(1);
            });
        });
        OperationGuard {
            state: self.state.clone(),
            name,
            route,
            finished: false,
        }
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        update(&self.state, |snapshot| {
            snapshot.endpoints_closed = snapshot.endpoints_closed.saturating_add(1)
        });
    }
}

pub(super) struct OperationGuard {
    state: Option<Arc<State>>,
    name: &'static str,
    route: Option<&'static str>,
    finished: bool,
}

impl OperationGuard {
    pub(super) fn finish(&mut self, error: Option<ErrorCode>) {
        self.finished = true;
        update(&self.state, |snapshot| {
            counts(snapshot, self.name, self.route, |entry| {
                entry.completed = entry.completed.saturating_add(1);
                if let Some(error) = error {
                    let name = match error {
                        ErrorCode::Unavailable => "unavailable",
                        ErrorCode::Rejected => "rejected",
                        ErrorCode::Timeout => "timeout",
                        ErrorCode::Closed => "closed",
                        ErrorCode::Invalid => "invalid",
                        ErrorCode::LanOff => "lan_off",
                        ErrorCode::Refused => "refused",
                        ErrorCode::Unreachable => "unreachable",
                    };
                    let count = entry.errors.entry(name).or_default();
                    *count = count.saturating_add(1);
                } else {
                    entry.ok = entry.ok.saturating_add(1);
                }
            });
        });
    }
}

impl Drop for OperationGuard {
    fn drop(&mut self) {
        if !self.finished {
            update(&self.state, |snapshot| {
                counts(snapshot, self.name, self.route, |entry| {
                    entry.cancelled = entry.cancelled.saturating_add(1);
                });
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::local_services::Endpoint as LocalEndpoint;
    use std::net::Ipv4Addr;

    static SERIAL: Mutex<()> = Mutex::new(());

    #[test]
    fn only_the_registered_account_records_fixed_operation_names_and_codes() {
        let _serial = SERIAL.lock().unwrap();
        let id = InstanceId::generate();
        let owned = observe(id).unwrap();
        let endpoint = Endpoint::start(id);
        endpoint.frame();
        let mut call =
            endpoint.operation(&Operation::Resolve("sensitive-host-never-recorded".into()));
        call.finish(Some(ErrorCode::Rejected));
        let other_id = InstanceId::generate();
        let other_endpoint = Endpoint::start(other_id);
        other_endpoint.frame();
        let other = observe(other_id).unwrap();
        assert_eq!(other.snapshot().frames_complete, 0);
        let value = serde_json::to_value(owned.snapshot()).unwrap();
        assert_eq!(value["operations"]["resolve"]["entered"], 1);
        assert_eq!(value["operations"]["resolve"]["errors"]["rejected"], 1);
        assert!(!value.to_string().contains("sensitive-host"));
    }

    #[test]
    fn cancelled_operations_and_endpoint_exit_are_observed_without_payloads() {
        let _serial = SERIAL.lock().unwrap();
        let id = InstanceId::generate();
        let owned = observe(id).unwrap();
        {
            let endpoint = Endpoint::start(id);
            endpoint.invalid();
            let _cancelled = endpoint.operation(&Operation::Close(7));
            let _connect = endpoint.operation(&Operation::Connect {
                connection: 8,
                ip: Ipv4Addr::LOCALHOST,
                port: 65432,
            });
        }
        let snapshot = owned.snapshot();
        assert_eq!(snapshot.endpoints_started, 1);
        assert_eq!(snapshot.endpoints_closed, 1);
        assert_eq!(snapshot.frames_invalid, 1);
        assert_eq!(snapshot.operations["close"].cancelled, 1);
        assert_eq!(snapshot.connection_routes["ordinary_loopback"].cancelled, 1);
    }

    #[test]
    fn connection_routes_keep_only_fixed_classes_without_addresses_or_ports() {
        let _serial = SERIAL.lock().unwrap();
        let owned = observe(InstanceId::generate()).unwrap();
        let endpoint = Endpoint::start(owned.account);
        for (id, ip) in [(1, Ipv4Addr::LOCALHOST), (2, Ipv4Addr::new(8, 8, 4, 4))] {
            endpoint
                .operation(&Operation::Connect {
                    connection: id,
                    ip,
                    port: 65432,
                })
                .finish(Some(ErrorCode::Rejected));
        }
        for (id, target) in [
            (3, BrowserLocalServiceTarget::Guest),
            (4, BrowserLocalServiceTarget::Host),
        ] {
            endpoint
                .operation(&Operation::LocalConnect {
                    connection: id,
                    destination: LocalEndpoint {
                        target,
                        port: 54321,
                    },
                    revision: 99,
                })
                .finish(None);
        }
        Endpoint::start(InstanceId::generate())
            .operation(&Operation::Connect {
                connection: 1,
                ip: Ipv4Addr::LOCALHOST,
                port: 65432,
            })
            .finish(None);
        let snapshot = owned.snapshot();
        assert_eq!(snapshot.connection_routes.len(), 4);
        assert_eq!(snapshot.operations["connect"].completed, 2);
        assert_eq!(snapshot.operations["connect"].errors["rejected"], 2);
        assert_eq!(snapshot.operations["local_connect"].ok, 2);
        for name in ["ordinary_loopback", "ordinary_nonloopback"] {
            assert_eq!(snapshot.connection_routes[name].entered, 1);
            assert_eq!(snapshot.connection_routes[name].errors["rejected"], 1);
        }
        for name in ["local_guest", "local_host"] {
            assert_eq!(snapshot.connection_routes[name].completed, 1);
            assert_eq!(snapshot.connection_routes[name].ok, 1);
        }
        let encoded = serde_json::to_string(&snapshot).unwrap();
        for secret in ["127.0.0.1", "8.8.4.4", "65432", "54321", "revision"] {
            assert!(!encoded.contains(secret));
        }
    }

    #[test]
    fn account_registration_is_bounded_and_raii_removal_allows_a_fresh_counter() {
        let _serial = SERIAL.lock().unwrap();
        let mut owned = (0..MAX_ACCOUNTS)
            .map(|_| observe(InstanceId::generate()).unwrap())
            .collect::<Vec<_>>();
        assert!(observe(InstanceId::generate()).is_err());
        assert!(observe(owned[0].account).is_err());
        let account = owned.pop().unwrap().account;
        let fresh = observe(account).unwrap();
        assert_eq!(fresh.snapshot().endpoints_started, 0);
    }
}
