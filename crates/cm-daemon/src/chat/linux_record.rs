//! Asks an account's Linux for pieces of a conversation's record that is only there, for its
//! reader (`cm_conversations::history`). Each question looks the account up anew: one started
//! again since answers for itself.

use std::sync::Arc;
use std::time::Duration;

use cm_conversations::history::{Ask, FarError};
use cm_model::InstanceId;
use cm_proto::InstanceState;
use tokio::runtime::Handle;

use crate::daemon::Daemon;

/// How long one piece may take to come.
const PIECE_WAIT: Duration = Duration::from_secs(30);

/// It blocks: only for a thread that may (`spawn_blocking`).
pub(super) fn asker(daemon: &Arc<Daemon>, instance: InstanceId) -> Ask {
    let daemon = Arc::downgrade(daemon);
    let runtime = Handle::current();
    Box::new(move |argv, limit| {
        let account = daemon
            .upgrade()
            .and_then(|daemon| daemon.instances.get(instance))
            .filter(|handle| {
                handle.with_status(|status| matches!(status.state, InstanceState::Running))
            })
            .and_then(|handle| handle.account().cloned())
            .ok_or(FarError::NotRunning)?;
        runtime
            .block_on(account.service_output(argv, limit, PIECE_WAIT))
            .map_err(|error| {
                tracing::debug!(%instance, %error, "an account's Linux gave no piece of a record");
                FarError::NoAnswer
            })
    })
}
