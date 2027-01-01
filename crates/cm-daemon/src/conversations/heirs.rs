//! Accounts that share a project's folder go by each other's word on whose sub-session a
//! conversation is (`links.rs`), and which goes on as a copy of which (`copies.rs`). Once the one
//! that was told is deleted the others go on by what it said, which the store leaves them as it
//! goes: of the conversations they can see too, which is looked up here just before.

use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::ApiError;
use cm_store::Heir;

use crate::chat::sees_which;
use crate::daemon::Daemon;

/// How long the records of each account may take to say what they have.
const LOOK_WAIT: Duration = Duration::from_secs(10);

/// The accounts that stay as `id` is deleted, and what each can see of what that one knows.
pub(crate) async fn heirs(daemon: &Daemon, id: InstanceId) -> Result<Vec<Heir>, ApiError> {
    let (told, accounts) = daemon
        .store
        .call(move |store| {
            let mut told = store.conversations_told_of(id)?;
            told.extend(store.conversations_copied_in(id)?);
            Ok((told, store.list_instances()?))
        })
        .await?;
    let mut heirs = Vec::new();
    if told.is_empty() {
        return Ok(heirs);
    }
    for instance in accounts.into_iter().map(|account| account.id) {
        if instance == id {
            continue;
        }
        let sees = sees_which(daemon, instance, told.clone(), LOOK_WAIT).await;
        let sees = sees.unwrap_or_else(|error| {
            tracing::warn!(%instance, code = %error.code, "an account goes on by the word of a deleted one without its titles");
            None
        });
        heirs.push(Heir { instance, sees });
    }
    Ok(heirs)
}
