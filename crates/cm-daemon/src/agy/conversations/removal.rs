//! Deletes conversations, there and here. Each is noted first as one that is to go: whatever
//! happens to Linux meanwhile, it is in no list any more, and goes for good when Linux runs next.

use std::sync::Arc;
use std::time::Duration;

use cm_instance::{AgyCleaned, AgyOpen};
use cm_model::InstanceId;
use cm_proto::ApiError;
use tokio::time::Instant;

use super::{installed, noted_as};
use crate::agy::AGY;
use crate::chat::agy::kept;
use crate::daemon::Daemon;
use crate::errors::internal;
use crate::runtime::Account;

/// How long the app's own program may take to let go of one, and how often that is looked at.
const LET_GO: Duration = Duration::from_secs(10);
const LOOK_EVERY: Duration = Duration::from_millis(300);

/// What became of a conversation the person deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Removed {
    /// It is gone for good.
    Gone { was_there: bool },
    /// Nothing here has it any more, and Linux has it no more once it runs next.
    Later,
    /// Somebody has it open there: it is as it was.
    Open(AgyOpen),
}

/// Deletes `conversation`. `was_ours`: the app had it open until just now.
pub(crate) async fn delete(
    daemon: &Daemon,
    id: InstanceId,
    conversation: &str,
    was_ours: bool,
) -> Result<Removed, ApiError> {
    let held = daemon.conversation_index.agy.of(id);
    // A list that is being read would bring it back.
    let _alone = held.read.lock().await;
    let _unread = held.past.lock().await;
    let is_noted = noted_as(daemon, id, conversation).await? == Some(AGY);
    let gone = [conversation.to_owned()];
    daemon
        .store
        .call(move |store| store.mark_provider_conversations_deleted(id, &gone))
        .await?;
    // Not before it is marked: whatever finishes later finds it.
    let cleaned = match installed(daemon, id) {
        Some(account) => Some(clean(&account, conversation, was_ours).await),
        None => None,
    };
    match cleaned {
        Some(Ok(AgyCleaned::Gone { was_there })) => {
            forget_copy(daemon, id, conversation).await?;
            forget(daemon, id, conversation).await?;
            Ok(Removed::Gone {
                was_there: was_there || is_noted,
            })
        }
        Some(Ok(AgyCleaned::Open(open))) => {
            keep(daemon, id, conversation).await?;
            Ok(Removed::Open(open))
        }
        Some(Ok(AgyCleaned::Kept)) => {
            keep(daemon, id, conversation).await?;
            Err(ApiError::internal("agy did not delete the conversation"))
        }
        // Nothing would know that it is to go.
        Some(Err(error)) if !is_noted => Err(error),
        None if !is_noted => Ok(Removed::Gone { was_there: false }),
        waits => {
            if let Some(Err(error)) = waits {
                tracing::warn!(instance = %id, code = %error.code, reason = %error.message, "a conversation with agy is deleted there later");
            }
            forget_copy(daemon, id, conversation).await?;
            Ok(Removed::Later)
        }
    }
}

async fn clean(
    account: &Account,
    conversation: &str,
    was_ours: bool,
) -> Result<AgyCleaned, ApiError> {
    let until = Instant::now() + LET_GO;
    loop {
        let cleaned = account.delete_agy_conversation(conversation).await?;
        let is_going = matches!(
            cleaned,
            AgyCleaned::Open(AgyOpen {
                in_terminal: false,
                ..
            })
        );
        if !(is_going && was_ours) || Instant::now() >= until {
            return Ok(cleaned);
        }
        tokio::time::sleep(LOOK_EVERY).await;
    }
}

/// Deletes what waited for the account's agy to be there.
pub(super) async fn finish(daemon: Arc<Daemon>, id: InstanceId) {
    let held = daemon.conversation_index.agy.of(id);
    let _alone = held.read.lock().await;
    let _unread = held.past.lock().await;
    let Some(account) = installed(&daemon, id) else {
        return;
    };
    let shutdown = daemon.shutdown.clone();
    let finishing = finish_with(&daemon, id, &account);
    if let Some(Err(error)) = shutdown.run_until_cancelled(finishing).await {
        tracing::warn!(instance = %id, code = %error.code, reason = %error.message, "conversations with agy wait still to be deleted");
    }
}

async fn finish_with(daemon: &Daemon, id: InstanceId, account: &Account) -> Result<(), ApiError> {
    let waiting = daemon
        .store
        .call(move |store| store.provider_conversations_to_delete(id, AGY))
        .await?;
    for one in waiting {
        match account.delete_agy_conversation(&one).await? {
            AgyCleaned::Gone { .. } => {
                forget_copy(daemon, id, &one).await?;
                forget(daemon, id, &one).await?;
                tracing::info!(instance = %id, "deleted a conversation with agy that waited for Linux");
            }
            // Somebody took it up in a terminal since, so it is not to go any more.
            AgyCleaned::Open(_) => {
                keep(daemon, id, &one).await?;
                crate::conversations::index_changed(daemon, id);
            }
            AgyCleaned::Kept => {
                tracing::warn!(instance = %id, "agy did not delete a conversation");
            }
        }
    }
    Ok(())
}

async fn forget(daemon: &Daemon, id: InstanceId, conversation: &str) -> Result<(), ApiError> {
    let gone = [conversation.to_owned()];
    daemon
        .store
        .call(move |store| store.forget_provider_conversations(id, &gone))
        .await
}

async fn keep(daemon: &Daemon, id: InstanceId, conversation: &str) -> Result<(), ApiError> {
    let kept = conversation.to_owned();
    daemon
        .store
        .call(move |store| store.keep_provider_conversation(id, &kept))
        .await
}

/// What was said in it and is kept here.
async fn forget_copy(daemon: &Daemon, id: InstanceId, conversation: &str) -> Result<(), ApiError> {
    let folder = daemon.paths.instance_dir(id);
    let gone = conversation.to_owned();
    tokio::task::spawn_blocking(move || kept::remove(&folder, &gone))
        .await
        .map_err(|error| internal("deleting a kept conversation stopped", &error))?
        .map_err(|error| internal("could not delete what was kept of a conversation", &error))
}
