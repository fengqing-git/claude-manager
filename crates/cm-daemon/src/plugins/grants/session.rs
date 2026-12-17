//! One connection of a granted session, from the moment it is let in until it is over.

use std::sync::Arc;

use cm_proto::ApiError;
use serde_json::Value;
use uuid::Uuid;

use super::Grants;

/// Counts as one of the session's connections until it is dropped.
pub(crate) struct Session {
    pub(super) grants: Arc<Grants>,
    /// The session's id.
    pub(super) id: Uuid,
    /// Which of its connections this is.
    pub(super) number: u64,
}

/// What becomes of a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Passage {
    Open,
    /// It is left to the person at this computer; the connection goes on.
    Refused(ApiError),
    /// The session is over: the connection closes without an answer.
    Over,
}

impl Session {
    /// The daemon welcomed the other side, so the session is in use.
    pub(crate) fn greeted(&self) {
        self.grants.greeted(self.id, self.number);
    }

    pub(crate) fn goes_on(&self) -> bool {
        self.grants.goes_on(self.id)
    }

    pub(crate) fn passage(&self, method: &str, params: &Value) -> Passage {
        self.grants.passage(self.id, method, params)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.grants.disconnected(self.id, self.number);
    }
}
