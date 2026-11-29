use std::collections::HashMap;

use cm_model::SessionId;
use cm_proto::{NoticeCode, SessionInfo};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

/// The sessions open in one account.
#[derive(Default)]
pub(super) struct Sessions {
    entries: HashMap<SessionId, Entry>,
}

struct Entry {
    info: SessionInfo,
    terminate: CancellationToken,
    ending: oneshot::Sender<NoticeCode>,
}

impl Sessions {
    /// Tracks a new session. The receiver learns why, if the account ends the session.
    pub(super) fn add(
        &mut self,
        info: SessionInfo,
        terminate: CancellationToken,
    ) -> oneshot::Receiver<NoticeCode> {
        let (ending, receiver) = oneshot::channel();
        self.entries.insert(
            info.id,
            Entry {
                info,
                terminate,
                ending,
            },
        );
        receiver
    }

    /// Forgets a session that ended; false if it was not tracked.
    pub(super) fn remove(&mut self, id: SessionId) -> bool {
        self.entries.remove(&id).is_some()
    }

    /// Tells every session why it ends, stops its program, and forgets it.
    pub(super) fn end_all(&mut self, reason: NoticeCode) -> Vec<SessionId> {
        self.entries
            .drain()
            .map(|(id, entry)| {
                // The session may already be going away on its own.
                let _ = entry.ending.send(reason);
                entry.terminate.cancel();
                id
            })
            .collect()
    }

    /// Oldest first.
    pub(super) fn infos(&self) -> Vec<SessionInfo> {
        let mut infos: Vec<SessionInfo> = self
            .entries
            .values()
            .map(|entry| entry.info.clone())
            .collect();
        infos.sort_by_key(|info| info.started_at);
        infos
    }

    pub(super) fn count(&self) -> u32 {
        u32::try_from(self.entries.len()).unwrap_or(u32::MAX)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
