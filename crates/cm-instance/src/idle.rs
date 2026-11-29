//! Graceful stop after a stretch without sessions, provisioning or holds.
//! The limit can change at any time (`InstanceRuntime::set_idle_limit`).
//!
//! Timers use Tokio's monotonic clock, which does not advance while the Mac
//! sleeps, so sleeping never counts as idle time.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;

use crate::activity::ActivityCounts;
use crate::lifecycle;
use crate::runtime::Inner;
use crate::spec::StopMode;
use crate::state::{InstanceState, StopCause};

/// Follows the limit as it changes; `None` never stops. A change restarts the countdown.
pub(crate) async fn run(inner: Arc<Inner>, mut limit: watch::Receiver<Option<Duration>>) {
    let mut state = inner.state.subscribe();
    let mut activity = inner.activity.subscribe();
    loop {
        let current = state.borrow_and_update().clone();
        let counts = *activity.borrow_and_update();
        let current_limit = *limit.borrow_and_update();
        let deadline = current_limit.filter(|_| is_idle(&current, &counts));
        let timer = async {
            match deadline {
                Some(limit) => tokio::time::sleep(limit).await,
                None => std::future::pending::<()>().await,
            }
        };
        tokio::select! {
            () = inner.shutdown.cancelled() => return,
            changed = state.changed() => if changed.is_err() { return },
            changed = activity.changed() => if changed.is_err() { return },
            changed = limit.changed() => if changed.is_err() { return },
            () = timer => {
                tracing::info!(
                    instance = %inner.spec.id,
                    idle_s = deadline.unwrap_or_default().as_secs(),
                    "stopping Linux after being idle"
                );
                if let Err(error) = lifecycle::stop(&inner, StopMode::Graceful, StopCause::Idle).await {
                    tracing::warn!(instance = %inner.spec.id, %error, "idle stop failed");
                }
            }
        }
    }
}

/// Ready with provisioning settled, and nobody using or holding the account.
pub(crate) fn is_idle(state: &InstanceState, activity: &ActivityCounts) -> bool {
    is_unheld(state, activity) && activity.sessions == 0
}

/// Ready with provisioning settled and nothing holding the account; its sessions, if any, may
/// still be in use. Memory can go back once they are quiet (`memory_trim`).
pub(crate) fn is_unheld(state: &InstanceState, activity: &ActivityCounts) -> bool {
    let is_settled = matches!(
        state,
        InstanceState::Ready { provisioning } if provisioning.is_settled()
    );
    is_settled && activity.holds == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Provisioning;

    #[test]
    fn only_a_settled_ready_vm_without_activity_is_idle() {
        let ready = |provisioning| InstanceState::Ready { provisioning };
        let none = ActivityCounts::default();
        let one_session = ActivityCounts {
            sessions: 1,
            holds: 0,
        };
        assert!(is_idle(&ready(Provisioning::Done), &none));
        assert!(is_idle(&ready(Provisioning::Failed("x".into())), &none));
        assert!(!is_idle(&ready(Provisioning::Pending), &none));
        assert!(!is_idle(
            &ready(Provisioning::Running(crate::state::ProvisionStep::Packages)),
            &none
        ));
        assert!(!is_idle(&ready(Provisioning::Done), &one_session));
        assert!(!is_idle(&InstanceState::Starting, &none));
    }
}
