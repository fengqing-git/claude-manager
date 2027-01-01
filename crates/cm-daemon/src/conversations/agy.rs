//! What the person does to a conversation with the account's agy. agy has it, not the app, and it
//! is deleted there (`crate::agy::conversations`); while Linux is off it goes from here at once,
//! and from there when it runs next. The title is the app's alone, as of one with Claude: agy has
//! no way to be told of it.

use std::collections::HashSet;

use cm_model::{Instance, Provider};
use cm_proto::{ApiError, ConversationDeleted};

use super::delete::{in_use, runs};
use super::{index, labels};
use crate::agy::conversations::{self, Removed};
use crate::daemon::Daemon;

/// A tab that has it open here is ended first where the person agreed to it. One that a terminal or
/// another program has open is left alone.
pub(super) async fn delete(
    daemon: &Daemon,
    instance: &Instance,
    session: String,
    stop: bool,
) -> Result<ConversationDeleted, ApiError> {
    cm_proto::provider::require(instance, Provider::Antigravity)?;
    let id = instance.id;
    let session = &daemon.chat.id_now(id, session);
    // No terminal opens it, and nothing here takes it up, until it is gone.
    let _held = daemon.chat.hold(id, session).await?;
    let ours = daemon.chat.live_session(id, session);
    if !stop && ours.as_ref().is_some_and(|live| runs(live)) {
        return Err(in_use("linux"));
    }
    let has_ended_ours = ours.is_some();
    if let Some(live) = ours {
        // Else it would be taken for a break, and opened again.
        daemon.chat.end_and_remove(&live).await;
        index::changed(daemon, id);
    }
    let was_there = match conversations::delete(daemon, id, session, has_ended_ours).await? {
        Removed::Gone { was_there } => was_there,
        Removed::Later => true,
        Removed::Open(open) if open.in_terminal => return Err(in_use("terminal")),
        // Such as an editor's own agy, which may have no window that could be closed.
        Removed::Open(_) => return Err(in_use("elsewhere")),
    };
    if !was_there && !has_ended_ours {
        return Err(ApiError::not_found("conversation", session));
    }
    let forgotten = daemon.store.call({
        let gone = session.clone();
        move |store| {
            store.forget_conversation_links(id, &gone)?;
            store.forget_conversation(id, &gone)
        }
    });
    let was_labelled = forgotten.await?;
    super::between::forget(daemon, id, HashSet::from([session.clone()])).await;
    if was_labelled {
        labels::changed(daemon, id).await?;
    }
    index::changed(daemon, id);
    tracing::info!(instance = %id, "deleted a conversation with agy");
    Ok(ConversationDeleted {
        removed: u32::from(was_there),
        is_kept_for_forks: false,
    })
}
