//! Background recovery: while the proxy is down or rejecting our credentials, probe
//! it with growing pauses until it works again. Nothing is probed while it is usable.

use std::sync::Arc;
use std::time::Duration;

use tokio::time::sleep;
use tracing::{debug, info};

use crate::shared::Shared;

const BACKOFF: [Duration; 5] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(10),
    Duration::from_secs(30),
];

pub(crate) async fn run(shared: Arc<Shared>) {
    let mut health = shared.health.subscribe();
    loop {
        let is_unusable = tokio::select! {
            () = shared.token.cancelled() => return,
            state = health.wait_for(|state| !state.accepts_new_connections()) => state.is_ok(),
        };
        if !is_unusable {
            return;
        }
        probe_until_usable(&shared).await;
        if shared.token.is_cancelled() {
            return;
        }
    }
}

async fn probe_until_usable(shared: &Shared) {
    let last = BACKOFF[BACKOFF.len() - 1];
    for delay in BACKOFF.into_iter().chain(std::iter::repeat(last)) {
        tokio::select! {
            () = shared.token.cancelled() => return,
            () = sleep(delay) => {}
        }
        if shared.health.current().accepts_new_connections() {
            return;
        }
        let dialer = shared.dialer();
        let target = shared.probe_target();
        let result = tokio::select! {
            () = shared.token.cancelled() => return,
            result = dialer.probe(target) => result,
        };
        match result {
            Ok(round_trip) => info!(?round_trip, "proxy reachable again"),
            Err(error) => debug!(%error, "proxy probe failed"),
        }
        if shared.health.current().accepts_new_connections() {
            return;
        }
    }
}
