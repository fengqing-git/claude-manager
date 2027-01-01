//! Which conversations an account can see: those open in it, and those its records on this
//! computer have. That is asked again and again for as long as conversations run, so what a look
//! through the records found, or that it found nothing out, stands for a while.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use cm_model::InstanceId;
use tokio::time::Instant;

use super::family;
use crate::chat::service::ChatService;

/// How many ticks of the service what a look found stands for.
const STANDS_FOR: u32 = 10;

/// How lately the account's records are to have been looked through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Look {
    Anew,
    Lately,
}

/// What the looks of the last while found, by account and session.
#[derive(Default)]
pub(super) struct Looks(HashMap<(InstanceId, String), Found>);

struct Found {
    /// None where the records could not be read.
    is_seen: Option<bool>,
    at: Instant,
}

/// Whether `instance` can see each of `sessions`; none of those where that could not be told.
pub(super) async fn sees(
    service: &ChatService,
    instance: InstanceId,
    sessions: HashSet<String>,
    look: Look,
) -> HashMap<String, bool> {
    let mut seen = HashMap::new();
    let mut asked = HashSet::new();
    let stands_for = service.tick() * STANDS_FOR;
    for session in sessions {
        let is_open = family::running(service, instance, &session).is_some();
        let known = match look {
            Look::Lately if !is_open => found_lately(service, instance, &session, stands_for),
            Look::Lately | Look::Anew => is_open.then_some(Some(true)),
        };
        match known {
            Some(Some(is_seen)) => {
                seen.insert(session, is_seen);
            }
            Some(None) => {}
            None => {
                asked.insert(session);
            }
        }
    }
    if asked.is_empty() {
        return seen;
    }
    let archive = &service.surroundings.archive;
    let found = archive.sees_which(instance, asked.clone()).await;
    let found = found.inspect_err(|error| {
        tracing::debug!(%instance, code = %error.code, "what an account can see is asked for again later");
    });
    let at = Instant::now();
    let mut state = service.sub_sessions.lock();
    let looks = &mut state.looks.0;
    looks.retain(|_, found| at.saturating_duration_since(found.at) < stands_for);
    for session in asked {
        let is_seen = found.as_ref().ok().map(|found| found.contains(&session));
        let of = (instance, session.clone());
        looks.insert(of, Found { is_seen, at });
        if let Some(is_seen) = is_seen {
            seen.insert(session, is_seen);
        }
    }
    seen
}

fn found_lately(
    service: &ChatService,
    instance: InstanceId,
    session: &str,
    stands_for: Duration,
) -> Option<Option<bool>> {
    let state = service.sub_sessions.lock();
    let found = state.looks.0.get(&(instance, session.to_owned()))?;
    (found.at.elapsed() < stands_for).then_some(found.is_seen)
}
