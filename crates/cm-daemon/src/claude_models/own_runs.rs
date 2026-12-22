//! The sessions of the daemon's own readings. An organization's managed hooks run in them like in
//! any other, and tell monitoring of a session that began and ended; nobody worked in it, so
//! monitoring passes over what they say of it (`monitoring/run/lines.rs`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How long after a reading its hooks' lines may still come in.
const REMEMBERED: Duration = Duration::from_mins(10);

/// Each session, and when its reading was over.
type Sessions = HashMap<String, Option<Instant>>;

#[derive(Debug, Clone, Default)]
pub(crate) struct OwnRuns(Arc<Mutex<Sessions>>);

impl OwnRuns {
    fn sessions(&self) -> MutexGuard<'_, Sessions> {
        // Plain values; whole after any panic.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A session of its own for a reading, known as one until a while after it is dropped.
    pub(crate) fn begin(&self) -> OwnRun {
        let session = uuid::Uuid::new_v4().to_string();
        let mut sessions = self.sessions();
        sessions.retain(|_, over| over.is_none_or(|over| over.elapsed() < REMEMBERED));
        sessions.insert(session.clone(), None);
        OwnRun {
            runs: self.clone(),
            session,
        }
    }

    pub(crate) fn has(&self, session: &str) -> bool {
        self.sessions()
            .get(session)
            .is_some_and(|over| over.is_none_or(|over| over.elapsed() < REMEMBERED))
    }
}

#[derive(Debug)]
pub(crate) struct OwnRun {
    runs: OwnRuns,
    session: String,
}

impl OwnRun {
    pub(crate) fn session(&self) -> &str {
        &self.session
    }
}

impl Drop for OwnRun {
    fn drop(&mut self) {
        let over = Some(Instant::now());
        self.runs.sessions().insert(self.session.clone(), over);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reading_is_known_as_one_until_a_while_after_it() {
        let runs = OwnRuns::default();
        let run = runs.begin();
        let session = run.session().to_owned();
        assert!(
            uuid::Uuid::parse_str(&session).is_ok(),
            "Claude Code takes no other"
        );
        assert!(runs.has(&session) && !runs.has("0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b"));
        drop(run);
        assert!(runs.has(&session), "its last hook may be late");
        let other = runs.begin();
        assert_ne!(other.session(), session);
    }
}
