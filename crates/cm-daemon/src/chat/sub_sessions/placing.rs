//! Keeping the account's links (`crate::conversations::Links`) in step with the conversations
//! that run. One started as a sub-session is put into them under its own id. One the account was
//! never told of goes by what another account was told, and that is put into them too: what
//! conversations may do with each other, all of it in one account, the account's own links alone
//! say. One that goes on in another session (`/clear`), or is named again, takes its place
//! along, and its sub-sessions that are open.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use cm_chat_proto::ChatRef;
use cm_model::InstanceId;
use cm_proto::chat::ChatListEntry;
use jiff::Timestamp;

use super::visible::{Look, sees};
use super::{SubSessions, delivery, family, handed_over};
use crate::chat::account_copy::AccountCopy;
use crate::chat::archive::model_id;
use crate::chat::runners::{LaunchStart, RunnerConfig, RunnerStatus};
use crate::chat::service::{ChatService, Live};
use crate::conversations::Whose;

/// Says of each of these, which nothing runs, whose sub-session it is to whoever looks from its
/// account.
pub(crate) async fn place_recent(service: &ChatService, recent: &mut [ChatListEntry]) {
    let archive = &service.surroundings.archive;
    let Some(store) = archive.links() else {
        return;
    };
    let links = store.links();
    let places: Vec<_> = recent
        .iter()
        .map(|entry| {
            let instance = model_id(entry.chat.instance);
            let seen = links.seen_from(instance, &entry.chat.session)?;
            Some(((instance, seen.parent?), seen.is_anothers))
        })
        .collect();
    // One look through the records of each account.
    let mut asked: HashMap<InstanceId, HashSet<String>> = HashMap::new();
    for ((instance, parent), is_anothers) in places.iter().flatten() {
        if *is_anothers {
            asked.entry(*instance).or_default().insert(parent.clone());
        }
    }
    let mut seen = HashSet::new();
    for (instance, parents) in asked {
        let found = archive.sees_which(instance, parents).await;
        let found = found.unwrap_or_default().into_iter();
        seen.extend(found.map(|parent| (instance, parent)));
    }
    for (entry, place) in recent.iter_mut().zip(places) {
        if let Some((above, is_anothers)) = place
            && (!is_anothers || seen.contains(&above))
        {
            entry.parent = Some(above.1);
        }
    }
}

/// What another account was told of `session`, and of those it is under, is put into the links of
/// `instance` where it was never told itself: it is nobody's there where the account can't see the
/// one above. Asked for as a conversation starts, or is put under another.
pub(crate) async fn hear_others(service: &ChatService, instance: InstanceId, session: &str) {
    hear(service, instance, session, Look::Anew).await;
}

/// [`hear_others`] of `live`, once it has an id of its own: again and again for as long as it runs.
pub(crate) async fn hear_while_running(service: &ChatService, live: &Live, now: &RunnerStatus) {
    if !live.is_teams() && !live.is_stand_in(&now.chat) && !family::is_apart(now) {
        let (instance, session) = (live.host.instance, &now.chat.session);
        hear(service, instance, session, Look::Lately).await;
    }
}

async fn hear(service: &ChatService, instance: InstanceId, session: &str, look: Look) {
    let Some(store) = service.surroundings.archive.links() else {
        return;
    };
    let mut chain = Vec::new();
    let mut at = Some(session.to_owned());
    while let Some(session) = at.take().filter(|_| chain.len() < family::MAX_HOPS) {
        let Some(place) = store.links().seen_from(instance, &session) else {
            break;
        };
        at.clone_from(&place.parent);
        chain.push((session, place));
    }
    let by_anothers = chain.iter().filter(|(_, place)| place.is_anothers);
    let above = by_anothers.filter_map(|(_, place)| place.parent.clone());
    let seen = sees(service, instance, above.collect(), look).await;
    let mut heard = Vec::new();
    for (session, place) in chain {
        let mut parent = place.parent;
        if place.is_anothers {
            if let Some(above) = &parent {
                match seen.get(above) {
                    Some(true) => {}
                    Some(false) => parent = None,
                    None => break,
                }
            }
            let known = store.links().whose(instance, &session);
            // Of what nobody else says any more nothing is left but what the account has.
            if known != parent.clone().map_or(Whose::Nobodys, Whose::Of)
                && !store.links().is_left(instance, &session)
            {
                heard.push((session, parent.clone(), place.title));
            }
        }
        if parent.is_none() {
            break;
        }
    }
    if heard.is_empty() {
        return;
    }
    let written = store.call(move |store| {
        // From the top down: what was known of those above may be out of date, and close a circle.
        for (session, parent, title) in heard.iter().rev() {
            let (parent, title) = (parent.as_deref(), title.as_deref());
            store.go_by_conversation_link(instance, session, parent, title)?;
        }
        Ok(())
    });
    if let Err(error) = written.await {
        tracing::warn!(%instance, code = %error.code, "what another account was told of a conversation was not kept");
    }
}

/// A conversation that is gone on with is whose sub-session the account's links say, where they
/// heard of it: not whose this start, or its last one, says.
pub(crate) fn place_start(service: &ChatService, instance: InstanceId, config: &mut RunnerConfig) {
    let LaunchStart::Resume { session } = &config.start else {
        return;
    };
    config.parent = match family::whose(service, instance, session) {
        Whose::Of(parent) => Some(parent),
        Whose::Nobodys => None,
        Whose::Unheard => return,
    };
    config.is_sub_session = config.parent.is_some();
}

/// How a conversation came by another id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Went {
    /// It is the same one, named at last or anew.
    Named,
    /// It goes on in another session, and leaves the one it was in to be read.
    On,
}

/// `live` was in `former` and is in `now`: the links hear of it, and what waits for it goes along.
/// To a copy for another account the links go with all else that is kept of it
/// (`chat::account_copy`), and here only what is open where the conversation left that copy too.
pub(crate) async fn went(
    service: &Arc<ChatService>,
    live: &Live,
    (former, now): (&ChatRef, &ChatRef),
    how: Went,
) {
    let (instance, session) = (live.host.instance, &now.session);
    let copies = live.host.lock().handing_over.clone();
    let is_copy = |copy: &AccountCopy| copy.from == former.session && copy.session == *session;
    if copies.iter().any(is_copy) {
        // The original, were it opened again before that, is not to find it.
        delivery::change(&service.sub_sessions, live, |_| true);
        return;
    }
    let mut left: Vec<String> = copies.into_iter().map(|copy| copy.from).collect();
    left.retain(|earlier| *earlier != former.session);
    left.push(former.session.clone());
    let store = service.surroundings.archive.links();
    if let Some(store) = store.filter(|_| !live.is_teams()) {
        // As the links may have those that are open: under the session each is in, or came from.
        let open: Vec<String> = family::children(service, live)
            .iter()
            .flat_map(|(child, status)| family::sessions_of(child, status))
            .collect();
        let (left, session) = (left.clone(), session.clone());
        let written = store.call(move |store| {
            let now = Timestamp::now();
            for left in &left {
                match how {
                    Went::Named => {
                        store.hand_over_conversation_links(instance, left, &session, now)?
                    }
                    Went::On => {
                        store.follow_conversation_links(instance, (left, &session), &open, now)?
                    }
                };
            }
            Ok(())
        });
        if let Err(error) = written.await {
            tracing::warn!(%instance, code = %error.code, "whose sub-session a conversation is was not kept under its new id");
            return;
        }
    }
    for left in &left {
        live.settle(left);
        if !live.is_teams() {
            handed_over(service, instance, left, session).await;
        }
    }
}

impl SubSessions {
    /// `live` was started as a sub-session and the account's links never heard of it: it is put
    /// into them, once it has an id of its own. Asked for once for each session it is in.
    pub(super) fn put_down(&self, service: &Arc<ChatService>, live: &Live, now: &RunnerStatus) {
        let Some(started_from) = &now.parent else {
            return;
        };
        let (instance, session) = (live.host.instance, now.chat.session.clone());
        let is_settled = !live.is_stand_in(&now.chat) && live.unsettled(now).is_empty();
        if !is_settled || family::whose(service, instance, &session) != Whose::Unheard {
            return;
        }
        {
            let mut state = self.lock();
            let followed = state.follow(live);
            if followed.unlinked.is_some() || followed.put_down.as_ref() == Some(&session) {
                return;
            }
            followed.put_down = Some(session.clone());
        }
        let Some(store) = service.surroundings.archive.links() else {
            return;
        };
        let parent = family::session_now(service, instance, started_from);
        // One taken up again goes by the title its agent gave it.
        let title = (!now.is_resumed && !now.title.trim().is_empty()).then(|| now.title.clone());
        tokio::spawn(async move {
            let written = store.call(move |store| {
                let title = title.as_deref();
                store.fill_in_conversation_link(
                    instance,
                    &session,
                    &parent,
                    title,
                    Timestamp::now(),
                )
            });
            if let Err(error) = written.await {
                tracing::warn!(%instance, code = %error.code, "whose sub-session a conversation is was not kept");
            }
        });
    }
}
