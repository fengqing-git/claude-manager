//! A conversation that goes on under another id, as itself or as a copy that took its place.
//! Whose sub-session it is and which are its own the account's links say, moved by whoever gave
//! it the id (`Store::hand_over_conversation_links`). What is kept of it by its session, what
//! waits to go into it (`outbox.rs`) and how it stands with its sub-sessions (`pairs.rs`), goes
//! along here.

use std::sync::Arc;

use cm_model::InstanceId;

use super::{delivery, exchanges, family};
use crate::chat::service::{ChatService, Live};
use crate::conversations::known_as;

/// The conversation open in the account that is in `session` itself now, but for a team's.
pub(crate) fn in_session(
    service: &ChatService,
    instance: InstanceId,
    session: &str,
) -> Option<Arc<Live>> {
    let mut lives = service.lives().into_iter();
    lives.find(|live| {
        live.host.instance == instance && !live.is_teams() && live.chat().session == session
    })
}

/// The account's conversation `former` goes on as `session`, as the links say by now. What waits
/// for it is handed to `session`, unless `former` itself still runs, in whichever account: that
/// is kept once for all of them. Said again, it changes nothing.
pub(crate) async fn handed_over(
    service: &Arc<ChatService>,
    instance: InstanceId,
    former: &str,
    session: &str,
) {
    let rules = &service.sub_sessions;
    let Some(folder) = rules.kept_folder() else {
        return;
    };
    // A copy for another account goes on being known by the id its original had, open or not.
    let known = match service.surroundings.archive.links() {
        Some(store) => known_as(&store, instance, session).await,
        None => None,
    };
    // It may have gone on from there in its turn, with what is kept of it in hand.
    let session = &*family::session_now(service, instance, session);
    let runs_former = |live: &Arc<Live>| {
        let has_ended = live.runner.status().borrow().ended.is_some();
        !has_ended && !live.is_teams() && live.chat().session == former
    };
    if former == session || service.lives().iter().any(runs_former) {
        return;
    }
    let live = in_session(service, instance, session);
    if let Some(live) = &live {
        let now = live.runner.status().borrow().clone();
        exchanges::changed(rules, live, &now);
    }
    let ids = (former, session);
    let turn = rules.keep_in_turn();
    delivery::carry(rules, &turn, live.as_deref(), &folder, ids);
    exchanges::carry(rules, &turn, live.as_ref(), &folder, ids);
    let known = known.or_else(|| {
        let status = live?.runner.status();
        let id = family::sub_session_id(&status.borrow());
        Some(id)
    });
    let known = known.as_deref().unwrap_or(session);
    if known != former
        && let Some(parent) = family::above(service, instance, session)
    {
        let running = in_session(service, instance, &parent);
        let ids = (former, known);
        exchanges::rename(rules, &turn, running.as_ref(), (&folder, &parent), ids);
    }
}
