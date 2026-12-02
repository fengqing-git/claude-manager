//! Which place each `claude` session of an account ended up in, for whoever counts a session as
//! the account's own (monitoring): known once its start is decided, after it opened.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cm_model::SessionId;
use tokio::sync::watch;

#[derive(Debug, Default)]
pub(crate) struct Places {
    /// Whether each open session works with the second place's sign-in.
    sessions: Mutex<HashMap<SessionId, bool>>,
    changed: watch::Sender<()>,
}

/// Forgets the session's place as it ends.
pub(crate) struct Placing {
    places: Arc<Places>,
    session: SessionId,
}

impl Places {
    pub(crate) fn begin(self: &Arc<Self>, session: SessionId) -> Placing {
        Placing {
            places: Arc::clone(self),
            session,
        }
    }

    /// Whether `session` works in the second place; `None` until it is decided, and once it ended.
    pub(crate) fn is_second(&self, session: SessionId) -> Option<bool> {
        self.lock().get(&session).copied()
    }

    pub(crate) fn decided(&self, session: SessionId, is_second: bool) {
        self.lock().insert(session, is_second);
        self.changed.send_replace(());
    }

    pub(crate) fn watch(&self) -> watch::Receiver<()> {
        self.changed.subscribe()
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<SessionId, bool>> {
        self.sessions.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Placing {
    pub(crate) fn decided(&self, is_second: bool) {
        self.places.decided(self.session, is_second);
    }
}

impl Drop for Placing {
    fn drop(&mut self) {
        self.places.lock().remove(&self.session);
    }
}
