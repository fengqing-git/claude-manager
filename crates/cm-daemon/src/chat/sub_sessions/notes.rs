//! The shared notes of a conversation that goes on in a copy for another account
//! (`chat::account_copy`): they stay in the folder they have, named after the conversation it all
//! began in, which the original still finds too. Linux clears a folder away once no conversation
//! among its members is there any more, so the copy becomes one of them.

use std::sync::Arc;

use cm_chat::wire::BridgeCommand;
use cm_model::InstanceId;

use super::{SubSessions, family};
use crate::chat::runners::{Runner, RunnerStatus};
use crate::chat::service::{ChatService, Live};
use crate::conversations::known_as;

/// The session that the notes of the group with `top` at its top are kept by.
pub(super) async fn kept_by(service: &ChatService, instance: InstanceId, top: String) -> String {
    let Some(store) = service.surroundings.archive.links() else {
        return top;
    };
    known_as(&store, instance, &top).await.unwrap_or(top)
}

/// `session` becomes a member of the notes of `group`, in the Linux that `runner`'s conversation
/// runs in.
pub(super) async fn name_member(runner: &dyn Runner, group: String, session: String) {
    let named = runner
        .ask(Box::new(move |_| BridgeCommand::NotesMember {
            group,
            session,
        }))
        .await;
    if named.is_err() {
        tracing::info!("a conversation could not be named a member of its group's notes");
    }
}

/// `session`, a copy that has what its original had, becomes a member of its group's notes. One
/// that is not up now does once it is.
pub(crate) async fn named_to_its_notes(
    service: &Arc<ChatService>,
    instance: InstanceId,
    session: &str,
) {
    let live = family::running(service, instance, session);
    let live = live.filter(|live| live.runner.status().borrow().is_linked);
    if let Some(live) = live
        && let Some(group) = family::group_of(service, &live).await
    {
        name_member(&*live.runner, group, session.to_owned()).await;
    }
}

impl SubSessions {
    /// `live` is up: should it be a copy, it is a member of its group's notes. Looked at once for
    /// each session it is in.
    pub(super) fn note_copy(
        &self,
        service: &Arc<ChatService>,
        live: &Arc<Live>,
        now: &RunnerStatus,
    ) {
        let session = &now.chat.session;
        if !now.is_linked || live.is_stand_in(&now.chat) {
            return;
        }
        let Some(store) = service.surroundings.archive.links() else {
            return;
        };
        {
            let mut state = self.lock();
            let followed = state.follow(live);
            if followed.noted.as_ref() == Some(session) {
                return;
            }
            followed.noted = Some(session.clone());
        }
        let (service, instance) = (Arc::clone(service), live.host.instance);
        let session = session.clone();
        tokio::spawn(async move {
            if known_as(&store, instance, &session).await.is_some() {
                named_to_its_notes(&service, instance, &session).await;
            }
        });
    }
}
