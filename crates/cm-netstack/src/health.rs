//! Proxy health: a small state machine fed by connect outcomes.
//!
//! Health only gates *new* connections. Existing flows are never touched by it.

use std::sync::Arc;

use parking_lot::Mutex;
use tokio::sync::watch;
use tracing::{info, warn};

use crate::events::{EventHub, NetEvent};
use crate::socks5::ConnectError;

/// Consecutive proxy faults that mark the proxy down.
const FAULTS_UNTIL_DOWN: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyHealth {
    /// No connection attempted since the proxy was configured.
    Unknown,
    Healthy,
    /// Recent proxy faults, but new connections are still attempted.
    Degraded,
    /// New connections fail immediately until a background probe succeeds.
    Down,
    /// The proxy rejected the credentials; sticky until reconfigured or a probe succeeds.
    AuthFailed,
}

impl ProxyHealth {
    pub fn accepts_new_connections(self) -> bool {
        !matches!(self, Self::Down | Self::AuthFailed)
    }
}

/// How a proxy connect attempt bears on health.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    Success,
    ProxyFault,
    AuthFailed,
    /// The proxy works but the destination failed (refused, unreachable, slow).
    Neutral,
}

impl Outcome {
    pub(crate) fn of<T>(result: &Result<T, ConnectError>) -> Self {
        match result {
            Ok(_) => Self::Success,
            Err(e) if e.is_auth_failure() => Self::AuthFailed,
            Err(e) if e.is_proxy_fault() => Self::ProxyFault,
            Err(_) => Self::Neutral,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct State {
    health: ProxyHealth,
    faults: u32,
}

/// Transition for an outcome observed by a guest connection or DNS upstream.
fn after_connect(state: State, outcome: Outcome) -> State {
    use ProxyHealth::*;
    match (outcome, state.health) {
        (Outcome::AuthFailed, _) => State {
            health: AuthFailed,
            faults: 0,
        },
        // Recovery from these states is the prober's job.
        (_, Down | AuthFailed) if outcome != Outcome::ProxyFault => state,
        (Outcome::Success, _) => State {
            health: Healthy,
            faults: 0,
        },
        (Outcome::Neutral, _) => state,
        (Outcome::ProxyFault, AuthFailed) => state,
        (Outcome::ProxyFault, _) => {
            let faults = state.faults.saturating_add(1);
            let health = if faults >= FAULTS_UNTIL_DOWN {
                Down
            } else {
                Degraded
            };
            State { health, faults }
        }
    }
}

/// Transition for an explicit probe: reaching the proxy and authenticating is enough.
fn after_probe(state: State, outcome: Outcome) -> State {
    match outcome {
        Outcome::Success | Outcome::Neutral => State {
            health: ProxyHealth::Healthy,
            faults: 0,
        },
        Outcome::AuthFailed | Outcome::ProxyFault => after_connect(state, outcome),
    }
}

pub(crate) struct Health {
    tx: watch::Sender<ProxyHealth>,
    inner: Mutex<Inner>,
    events: Arc<EventHub>,
}

struct Inner {
    epoch: u64,
    state: State,
}

impl Health {
    pub(crate) fn new(events: Arc<EventHub>, epoch: u64) -> Self {
        let (tx, _) = watch::channel(ProxyHealth::Unknown);
        Self {
            tx,
            inner: Mutex::new(Inner {
                epoch,
                state: State {
                    health: ProxyHealth::Unknown,
                    faults: 0,
                },
            }),
            events,
        }
    }

    pub(crate) fn current(&self) -> ProxyHealth {
        *self.tx.borrow()
    }

    pub(crate) fn subscribe(&self) -> watch::Receiver<ProxyHealth> {
        self.tx.subscribe()
    }

    /// Starts over for a newly configured proxy; outcomes from older epochs are ignored.
    pub(crate) fn reset(&self, epoch: u64) {
        let mut inner = self.inner.lock();
        inner.epoch = epoch;
        let initial = State {
            health: ProxyHealth::Unknown,
            faults: 0,
        };
        self.apply(&mut inner, initial);
    }

    pub(crate) fn record(&self, epoch: u64, outcome: Outcome) {
        self.update(epoch, |state| after_connect(state, outcome));
    }

    pub(crate) fn record_probe(&self, epoch: u64, outcome: Outcome) {
        self.update(epoch, |state| after_probe(state, outcome));
    }

    fn update(&self, epoch: u64, transition: impl FnOnce(State) -> State) {
        let mut inner = self.inner.lock();
        if inner.epoch != epoch {
            return;
        }
        let next = transition(inner.state);
        self.apply(&mut inner, next);
    }

    fn apply(&self, inner: &mut Inner, next: State) {
        let previous = inner.state.health;
        inner.state = next;
        if previous == next.health {
            return;
        }
        match next.health {
            ProxyHealth::Down | ProxyHealth::AuthFailed => {
                warn!(from = ?previous, to = ?next.health, "proxy health changed");
            }
            _ => info!(from = ?previous, to = ?next.health, "proxy health changed"),
        }
        self.tx.send_replace(next.health);
        self.events.emit(NetEvent::Health(next.health));
    }
}

#[cfg(test)]
mod tests {
    use super::ProxyHealth::*;
    use super::*;

    fn run(outcomes: &[Outcome]) -> ProxyHealth {
        let mut state = State {
            health: Unknown,
            faults: 0,
        };
        for &outcome in outcomes {
            state = after_connect(state, outcome);
        }
        state.health
    }

    #[test]
    fn success_makes_the_proxy_healthy() {
        assert_eq!(run(&[Outcome::Success]), Healthy);
    }

    #[test]
    fn three_consecutive_faults_mark_the_proxy_down() {
        use Outcome::*;
        assert_eq!(run(&[ProxyFault]), Degraded);
        assert_eq!(run(&[ProxyFault, ProxyFault]), Degraded);
        assert_eq!(run(&[ProxyFault, ProxyFault, ProxyFault]), Down);
        assert_eq!(run(&[Success, ProxyFault, ProxyFault, ProxyFault]), Down);
    }

    #[test]
    fn a_success_resets_the_fault_count() {
        use Outcome::*;
        assert_eq!(
            run(&[ProxyFault, ProxyFault, Success, ProxyFault]),
            Degraded
        );
    }

    #[test]
    fn destination_failures_never_degrade_the_proxy() {
        assert_eq!(run(&[Outcome::Neutral; 10]), Unknown);
        assert_eq!(
            run(&[Outcome::Success, Outcome::Neutral, Outcome::Neutral]),
            Healthy
        );
    }

    #[test]
    fn only_a_probe_recovers_from_down() {
        use Outcome::*;
        let down = State {
            health: Down,
            faults: 3,
        };
        assert_eq!(after_connect(down, Success).health, Down);
        assert_eq!(after_probe(down, Success).health, Healthy);
        assert_eq!(after_probe(down, Neutral).health, Healthy);
        assert_eq!(after_probe(down, ProxyFault).health, Down);
    }

    #[test]
    fn auth_failure_is_sticky_until_a_probe_succeeds() {
        use Outcome::*;
        let failed = after_connect(
            State {
                health: Healthy,
                faults: 0,
            },
            AuthFailed,
        );
        assert_eq!(failed.health, ProxyHealth::AuthFailed);
        assert_eq!(
            after_connect(failed, ProxyFault).health,
            ProxyHealth::AuthFailed
        );
        assert_eq!(
            after_connect(failed, Success).health,
            ProxyHealth::AuthFailed
        );
        assert_eq!(
            after_probe(failed, ProxyFault).health,
            ProxyHealth::AuthFailed
        );
        assert_eq!(after_probe(failed, Success).health, Healthy);
    }

    #[test]
    fn outcomes_from_a_replaced_proxy_are_ignored() {
        let health = Health::new(Arc::new(EventHub::new()), 1);
        health.reset(2);
        for _ in 0..3 {
            health.record(1, Outcome::ProxyFault);
        }
        assert_eq!(health.current(), Unknown);
        health.record(2, Outcome::Success);
        assert_eq!(health.current(), Healthy);
    }

    #[test]
    fn changes_are_broadcast_once() {
        let events = Arc::new(EventHub::new());
        let mut rx = events.subscribe();
        let health = Health::new(events, 0);
        health.record(0, Outcome::Success);
        health.record(0, Outcome::Success);
        assert_eq!(rx.try_recv().ok(), Some(NetEvent::Health(Healthy)));
        assert!(rx.try_recv().is_err());
    }
}
