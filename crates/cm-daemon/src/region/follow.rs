//! Keeping the time zone and language of accounts that run where their proxy exits: at once
//! when one comes up, gets another proxy or its proxy works again, and every few minutes.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use cm_model::{InstanceId, ProxyId};
use cm_proto::{ApiError, ErrorCode, Event, InstanceState, ProxyHealth};
use cm_store::RegionFollow;
use tokio::sync::broadcast::error::RecvError;
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep_until};

use super::Regions;
use super::apply::{Applied, apply};
use super::schedule::{Look, Outcome, Schedule};
use crate::daemon::Daemon;

/// Someone wants to know where a proxy exits; see [`Regions::look`].
pub(super) struct Ask {
    pub(super) proxy: ProxyId,
    pub(super) age: Option<Duration>,
}

/// Follows every proxy that an account that runs follows, until the daemon stops.
pub(crate) fn follow(daemon: &Arc<Daemon>) {
    let regions = Arc::clone(&daemon.regions);
    let asked = regions
        .asked
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    let Some(mut asks) = asked else {
        return;
    };
    let mut events = daemon.events.subscribe();
    let shutdown = daemon.shutdown.clone();
    let daemon = Arc::downgrade(daemon);
    tokio::spawn(async move {
        let fresh = Some(regions.timing.fresh);
        let mut schedule = Schedule::new(regions.timing);
        let mut heard = Heard::default();
        let mut looks = JoinSet::new();
        loop {
            let next = schedule.next();
            tokio::select! {
                () = shutdown.cancelled() => return,
                event = events.recv() => {
                    let wanted = match event {
                        Ok(Event::ProxyRemoved(removed)) => {
                            schedule.forget(removed.id);
                            regions.forget(removed.id);
                            continue;
                        }
                        Ok(event) => {
                            if let Some(proxy) = cut_off(&event) {
                                regions.doubt(proxy);
                            }
                            heard.event(&event, fresh)
                        }
                        // Something was missed: every account that runs may have.
                        Err(RecvError::Lagged(_)) => {
                            let Some(daemon) = daemon.upgrade() else { return };
                            heard.resume(&daemon);
                            heard.up.iter().map(|id| (*id, fresh)).collect()
                        }
                        Err(RecvError::Closed) => return,
                    };
                    if wanted.is_empty() {
                        continue;
                    }
                    let Some(daemon) = daemon.upgrade() else { return };
                    for (account, age) in wanted {
                        if let Some(proxy) = followed(&daemon, account).await {
                            schedule.ask(proxy, age, Instant::now());
                        }
                    }
                }
                Some(ask) = asks.recv() => schedule.ask(ask.proxy, ask.age, Instant::now()),
                Some(ended) = looks.join_next() => {
                    if let Ok((proxy, outcome)) = ended {
                        schedule.ended(proxy, outcome, Instant::now());
                    }
                }
                () = until(next) => {
                    let Some(daemon) = daemon.upgrade() else { return };
                    for due in schedule.take_due(Instant::now()) {
                        looks.spawn(look(Arc::clone(&daemon), due));
                    }
                }
            }
        }
    });
}

/// What the events said so far of the accounts that run.
#[derive(Default)]
struct Heard {
    up: HashSet<InstanceId>,
    /// Accounts whose proxy let nothing through when it was last heard of.
    cut_off: HashSet<InstanceId>,
}

impl Heard {
    /// The accounts whose proxy is to be asked now because of `event`, and how old an answer
    /// may be. One that came up takes what its start found; after an outage only a new one does.
    fn event(
        &mut self,
        event: &Event,
        fresh: Option<Duration>,
    ) -> Vec<(InstanceId, Option<Duration>)> {
        match event {
            Event::InstanceStatus(changed) => {
                let id = changed.instance;
                if changed.status.state != InstanceState::Running {
                    self.up.remove(&id);
                    self.cut_off.remove(&id);
                } else if self.up.insert(id) {
                    return vec![(id, fresh)];
                }
            }
            Event::ProxyHealth(changed) => match changed.health {
                ProxyHealth::Down | ProxyHealth::AuthFailed => {
                    self.cut_off.insert(changed.instance);
                }
                ProxyHealth::Healthy => {
                    if self.cut_off.remove(&changed.instance) {
                        return vec![(changed.instance, None)];
                    }
                }
                ProxyHealth::Unknown | ProxyHealth::Degraded => {}
            },
            Event::InstanceRemoved(removed) => {
                self.up.remove(&removed.id);
                self.cut_off.remove(&removed.id);
            }
            _ => {}
        }
        Vec::new()
    }

    /// Starts again from what runs now.
    fn resume(&mut self, daemon: &Daemon) {
        self.cut_off.clear();
        self.up = daemon
            .instances
            .all_with_ids()
            .into_iter()
            .filter(|(_, handle)| handle.status().state == InstanceState::Running)
            .map(|(id, _)| id)
            .collect();
    }
}

/// The proxy that lets nothing through any more, as `event` tells. Every account on it says so
/// for itself, before and after; Claude's site is asked once for all of them.
fn cut_off(event: &Event) -> Option<ProxyId> {
    match event {
        Event::ProxyHealth(changed)
            if matches!(changed.health, ProxyHealth::Down | ProxyHealth::AuthFailed) =>
        {
            changed.proxy
        }
        _ => None,
    }
}

/// The proxy the account follows, if it does.
async fn followed(daemon: &Daemon, id: InstanceId) -> Option<ProxyId> {
    let found = daemon.store.call(move |store| store.region(id)).await;
    match found {
        Ok(Some((account, region))) => account.proxy_id.filter(|_| follows(region.follow)),
        Ok(None) => None,
        Err(error) => {
            tracing::warn!(instance = %id, code = %error.code, "could not tell whether an account follows its proxy");
            None
        }
    }
}

fn follows(follow: RegionFollow) -> bool {
    matches!(follow, RegionFollow::Both | RegionFollow::Timezone)
}

/// Asks where a proxy exits, for every account that follows it.
async fn look(daemon: Arc<Daemon>, due: Look) -> (ProxyId, Outcome) {
    let proxy = due.proxy;
    let outcome = match look_for_all(&daemon, due).await {
        Ok(outcome) => outcome,
        Err(error) => {
            tracing::debug!(%proxy, code = %error.code, "could not find out where a proxy exits");
            match error.code {
                // Asking again would only bring the question for the Keychain back.
                ErrorCode::KeychainDenied => Outcome::Unwanted,
                _ => Outcome::Lacking,
            }
        }
    };
    (proxy, outcome)
}

async fn look_for_all(daemon: &Arc<Daemon>, due: Look) -> Result<Outcome, ApiError> {
    let proxy = due.proxy;
    let accounts = accounts_on(daemon, proxy).await?;
    if accounts.is_empty() || !(due.is_asked || is_any_up(daemon, &accounts)) {
        return Ok(Outcome::Unwanted);
    }
    let regions: &Arc<Regions> = &daemon.regions;
    let found = regions.find(proxy, due.age).await?;
    let mut outcome = if found.exit.awaits_claude {
        Outcome::Lacking
    } else {
        Outcome::Known
    };
    // Read again: accounts may have come and gone while the proxy was asked.
    let accounts = accounts_on(daemon, proxy).await?;
    for id in &accounts {
        match apply(daemon, *id, &found).await {
            Ok(Applied::Settled {
                is_guess: false, ..
            }) => {}
            Ok(
                Applied::Settled { .. } | Applied::Outdated | Applied::Unsure | Applied::Unknown,
            ) => {
                outcome = Outcome::Lacking;
            }
            Err(error) => {
                tracing::warn!(instance = %id, code = %error.code, "could not change the time zone of an account");
                outcome = Outcome::Lacking;
            }
        }
    }
    Ok(outcome)
}

fn is_any_up(daemon: &Daemon, accounts: &[InstanceId]) -> bool {
    accounts.iter().any(|id| {
        daemon
            .instances
            .get(*id)
            .is_some_and(|handle| handle.with_status(|status| status.state.is_active()))
    })
}

/// The accounts that have the proxy and follow it, running or not.
async fn accounts_on(daemon: &Daemon, proxy: ProxyId) -> Result<Vec<InstanceId>, ApiError> {
    let accounts = daemon.store.call(|store| store.regions()).await?;
    Ok(accounts
        .into_iter()
        .filter(|(account, region)| account.proxy_id == Some(proxy) && follows(region.follow))
        .map(|(account, _)| account.id)
        .collect())
}

async fn until(next: Option<Instant>) {
    match next {
        Some(at) => sleep_until(at).await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::{InstanceStatus, ProxyHealthChanged, StatusChanged};
    use jiff::Timestamp;

    use super::*;

    const FRESH: Option<Duration> = Some(Duration::from_secs(30));

    fn status(id: InstanceId, state: InstanceState) -> Event {
        let mut status = InstanceStatus::stopped(Timestamp::UNIX_EPOCH);
        status.state = state;
        Event::InstanceStatus(Box::new(StatusChanged {
            instance: id,
            status,
        }))
    }

    fn health(id: InstanceId, health: ProxyHealth) -> Event {
        Event::ProxyHealth(ProxyHealthChanged {
            instance: id,
            proxy: Some(ProxyId::generate()),
            health,
        })
    }

    #[test]
    fn an_account_that_comes_up_asks_once() {
        let mut heard = Heard::default();
        let id = InstanceId::generate();
        let running = status(id, InstanceState::Running);
        assert_eq!(heard.event(&running, FRESH), [(id, FRESH)]);
        assert_eq!(heard.event(&running, FRESH), [], "only another session");
        assert_eq!(heard.event(&status(id, InstanceState::Stopped), FRESH), []);
        assert_eq!(heard.event(&running, FRESH), [(id, FRESH)]);
    }

    #[test]
    fn a_proxy_that_works_again_is_asked_anew() {
        let mut heard = Heard::default();
        let id = InstanceId::generate();
        heard.event(&status(id, InstanceState::Running), FRESH);
        let healthy = health(id, ProxyHealth::Healthy);
        assert_eq!(heard.event(&healthy, FRESH), [], "it always worked");
        for lost in [ProxyHealth::Down, ProxyHealth::AuthFailed] {
            assert_eq!(heard.event(&health(id, lost), FRESH), []);
            assert_eq!(heard.event(&health(id, ProxyHealth::Degraded), FRESH), []);
            assert_eq!(heard.event(&healthy, FRESH), [(id, None)]);
            assert_eq!(heard.event(&healthy, FRESH), []);
        }
    }

    #[test]
    fn only_a_proxy_that_lets_nothing_through_is_in_doubt() {
        let id = InstanceId::generate();
        for lost in [ProxyHealth::Down, ProxyHealth::AuthFailed] {
            assert!(cut_off(&health(id, lost)).is_some());
        }
        for held in [
            ProxyHealth::Unknown,
            ProxyHealth::Healthy,
            ProxyHealth::Degraded,
        ] {
            assert_eq!(cut_off(&health(id, held)), None);
        }
        assert_eq!(cut_off(&status(id, InstanceState::Stopped)), None);
    }
}
