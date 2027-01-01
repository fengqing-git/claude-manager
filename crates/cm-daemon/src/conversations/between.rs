//! What waits to go into a conversation, and how it stands with its sub-sessions
//! (`chat::sub_sessions`), goes with it once it is deleted.

use std::collections::HashSet;
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::ApiError;

use crate::chat::sees_which;
use crate::daemon::Daemon;

/// How long the records of each other account may take to say what they have.
const LOOK_WAIT: Duration = Duration::from_secs(2);

/// `sessions` are gone from account `id` for good. What is kept of a conversation is kept by its
/// session alone, so that of one another account has a copy of stays: it may be the copy's.
pub(crate) async fn forget(daemon: &Daemon, id: InstanceId, sessions: HashSet<String>) {
    if let Err(error) = forget_gone(daemon, id, sessions).await {
        tracing::warn!(instance = %id, code = %error.code, "what waited for deleted conversations stays");
    }
}

async fn forget_gone(
    daemon: &Daemon,
    id: InstanceId,
    sessions: HashSet<String>,
) -> Result<(), ApiError> {
    let copied = copied(daemon, id, &sessions).await?;
    let gone: HashSet<String> = sessions.difference(&copied).cloned().collect();
    let copies = daemon.store.call(|store| store.known_copies()).await?;
    let stay = copies
        .into_iter()
        .filter(|copy| !gone.contains(&copy.session));
    let known = stay.map(|copy| copy.known_as).collect();
    daemon.chat.sub_sessions.deleted(&gone, &known);
    Ok(())
}

/// Those of `sessions` that another account was told of itself, or has a record of.
async fn copied(
    daemon: &Daemon,
    id: InstanceId,
    sessions: &HashSet<String>,
) -> Result<HashSet<String>, ApiError> {
    let asked = sessions.clone();
    let mut copied = daemon
        .store
        .call(move |store| store.conversations_told_elsewhere(id, &asked))
        .await?;
    for (other, _) in daemon.instances.all_with_ids() {
        let left: HashSet<String> = sessions.difference(&copied).cloned().collect();
        if other != id && !left.is_empty() {
            let seen = sees_which(daemon, other, left, LOOK_WAIT).await?;
            copied.extend(seen.unwrap_or_default());
        }
    }
    Ok(copied)
}
