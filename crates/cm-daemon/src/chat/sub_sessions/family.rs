//! Who is whose sub-session. The account's links say so (`crate::conversations::Links`), by the
//! sessions of the two, whether they are open or not and however they were opened. Only of a
//! conversation the links never heard does its own start count, which named the one it was started
//! from (`RunnerStatus::parent`); it is put into the links as soon as it has an id of its own
//! (`placing.rs`). A conversation a plugin opened is in no family: what its sub-sessions report
//! would reach the plugin, and what the plugin has it say would reach the one it is under.

use std::collections::HashSet;
use std::sync::Arc;

use cm_chat::conversation::ItemText;
use cm_chat_proto::ItemTextQuery;
use cm_model::InstanceId;

use super::model::MAX_ID_CHARS;
use super::notes;
use crate::chat::runners::RunnerStatus;
use crate::chat::service::{ChatService, Live};
use crate::conversations::Whose;

/// The whole of a reply read at most: a report keeps only its start and its end.
const MAX_REPLY_PAGES: usize = 16;
/// How many steps up a group is followed.
pub(super) const MAX_HOPS: usize = 16;

/// The id Claude knows a sub-session by: the session it was started under, which its host keeps
/// after a `/clear` too.
pub(super) fn sub_session_id(status: &RunnerStatus) -> String {
    status.chain.first().unwrap_or(&status.chat).session.clone()
}

/// The sessions the links may have a conversation under: the one it is in, and those it came from
/// that they have yet to hear of, the latest first.
pub(super) fn sessions_of(live: &Live, status: &RunnerStatus) -> Vec<String> {
    let mut sessions = vec![status.chat.session.clone()];
    sessions.extend(live.unsettled(status));
    sessions
}

/// Whose sub-session the account's links say that `session` is.
pub(crate) fn whose(service: &ChatService, instance: InstanceId, session: &str) -> Whose {
    let store = service.surroundings.archive.links();
    store.map_or(Whose::Unheard, |store| {
        store.links().whose(instance, session)
    })
}

/// The session of the conversation that `live` is a sub-session of, open or not; none for one of
/// the person's own.
pub(crate) fn parent_session(
    service: &ChatService,
    live: &Live,
    status: &RunnerStatus,
) -> Option<String> {
    if is_apart(status) {
        return None;
    }
    let instance = live.host.instance;
    for session in sessions_of(live, status) {
        match whose(service, instance, &session) {
            Whose::Of(parent) => return Some(parent),
            Whose::Nobodys => return None,
            Whose::Unheard => {}
        }
    }
    let started_from = status.parent.as_deref()?;
    Some(session_now(service, instance, started_from))
}

/// What the conversation that was in `session` is in now: it may have gone on from there
/// (`/clear`), or been named again. One that is in `session` itself, opened again beside what
/// went on from it, is that one.
pub(super) fn session_now(service: &ChatService, instance: InstanceId, session: &str) -> String {
    let lives = of_account(service, instance);
    let is_in = |(_, status): &(Arc<Live>, RunnerStatus)| status.chat.session == session;
    if lives.iter().any(is_in) {
        return session.to_owned();
    }
    let gone_on = lives.into_iter().find(|(live, status)| {
        let mut ran = status.chain.iter().chain(&live.stand_in);
        ran.any(|chat| chat.session == session)
    });
    gone_on.map_or_else(|| session.to_owned(), |(_, status)| status.chat.session)
}

/// The session of the conversation that the one in `session` is a sub-session of.
pub(super) fn above(service: &ChatService, instance: InstanceId, session: &str) -> Option<String> {
    if let Some((live, status)) = holding(service, instance, session) {
        return parent_session(service, &live, &status);
    }
    match whose(service, instance, session) {
        Whose::Of(parent) => Some(parent),
        Whose::Nobodys | Whose::Unheard => None,
    }
}

/// What a conversation goes by when an agent is told of it: its title, else its folder's name.
/// It stands between double quotes there, and has none itself: a plugin may have named it.
pub(super) fn title_of(live: &Live, status: &RunnerStatus) -> String {
    let title = if status.title.trim().is_empty() {
        let mut folders = live.host.cwd.rsplit(['/', '\\']);
        folders.find(|part| !part.is_empty()).unwrap_or_default()
    } else {
        &status.title
    };
    title.replace('"', "'")
}

/// Whether the conversation is one a plugin opened, until it ends, whoever drives it by now.
pub(super) fn is_apart(status: &RunnerStatus) -> bool {
    status.running.plugin.is_some()
}

/// Whether the account's conversation `session` runs, and is one a plugin opened.
pub(crate) fn runs_apart(service: &ChatService, instance: InstanceId, session: &str) -> bool {
    service.lives().iter().any(|live| {
        let status = live.runner.status();
        let status = status.borrow();
        live.host.instance == instance && status.chat.session == session && is_apart(&status)
    })
}

/// Every conversation the service runs for the account, with its status now, but a team's and
/// those a plugin opened.
fn of_account(service: &ChatService, instance: InstanceId) -> Vec<(Arc<Live>, RunnerStatus)> {
    service
        .lives()
        .into_iter()
        .filter(|live| live.host.instance == instance && !live.is_teams())
        .map(|live| {
            let status = live.runner.status().borrow().clone();
            (live, status)
        })
        .filter(|(_, status)| !is_apart(status))
        .collect()
}

/// Whether what went on from `live`, which was opened again since, is open under the same
/// conversation: of the two, which go by one id to Claude there, that one is its sub-session. Not
/// once that one ended while `live` runs.
pub(super) fn is_left_behind(service: &ChatService, live: &Live, status: &RunnerStatus) -> bool {
    let parent = parent_session(service, live, status);
    is_left_behind_under(service, live, status, parent.as_deref())
}

/// The same of `live` under `parent`, which it may have left since. `status` may be of before it
/// went on itself.
fn is_left_behind_under(
    service: &ChatService,
    live: &Live,
    status: &RunnerStatus,
    parent: Option<&str>,
) -> bool {
    if !status.chain.is_empty() {
        return false;
    }
    let counts = |other: &RunnerStatus| other.ended.is_none() || status.ended.is_some();
    let mut gone_on = of_account(service, live.host.instance);
    gone_on.retain(|(other, its)| {
        other.host.id != live.host.id && its.chain.first() == Some(&status.chat) && counts(its)
    });
    let mut parents = gone_on
        .iter()
        .map(|(other, its)| parent_session(service, other, its));
    parents.any(|its| its.as_deref() == parent)
}

/// Whether another conversation that goes by the id of `live` is under `parent`, one that went on
/// from it or a copy that is not open: what is kept there by that id is that one's.
pub(super) fn has_another_under(
    service: &ChatService,
    live: &Live,
    status: &RunnerStatus,
    parent: &str,
) -> bool {
    let id = sub_session_id(status);
    let past = status.chain.iter().chain([&status.chat]);
    let past: Vec<&str> = past.map(|chat| &*chat.session).collect();
    is_left_behind_under(service, live, status, Some(parent))
        || has_copy_under(service, live.host.instance, (&id, parent), &past)
}

/// Whether a copy that goes by `id` is under `parent`, open or not, but for those that the
/// conversation which was in `past` went on from.
pub(super) fn has_copy_under(
    service: &ChatService,
    instance: InstanceId,
    (id, parent): (&str, &str),
    past: &[&str],
) -> bool {
    let store = service.surroundings.archive.links();
    store.is_some_and(|store| {
        let links = store.links();
        links.has_copy_under(instance, (id, parent), past)
    })
}

/// The sub-sessions of `parent`'s conversation, open in the service, oldest first; of those that
/// go by one id the one that counts.
pub(super) fn children(service: &ChatService, parent: &Live) -> Vec<(Arc<Live>, RunnerStatus)> {
    let own = parent.runner.status().borrow().clone();
    if is_apart(&own) {
        return Vec::new();
    }
    let sessions = sessions_of(parent, &own);
    let mut found = of_account(service, parent.host.instance);
    found.retain(|(live, status)| {
        parent_session(service, live, status).is_some_and(|of| sessions.contains(&of))
            && !is_left_behind(service, live, status)
    });
    let runs = found.iter().filter(|(_, status)| status.ended.is_none());
    let running: HashSet<String> = runs.map(|(_, status)| sub_session_id(status)).collect();
    found
        .retain(|(_, status)| status.ended.is_none() || !running.contains(&sub_session_id(status)));
    found.sort_by_key(|(live, _)| live.host.created_at);
    found
}

/// The one of `children` Claude knows as `id`: by the session it was started under, else by the
/// one it is in now, or the stand-in it was told to have started as.
pub(super) fn find<'a>(
    children: &'a [(Arc<Live>, RunnerStatus)],
    id: &str,
) -> Option<&'a (Arc<Live>, RunnerStatus)> {
    let mut started = children.iter();
    let started = started.find(|(_, status)| sub_session_id(status) == id);
    started.or_else(|| {
        let mut now = children.iter();
        now.find(|(live, status)| {
            let stand_in = live.stand_in.as_ref();
            status.chat.session == id || stand_in.is_some_and(|chat| chat.session == id)
        })
    })
}

/// The sub-sessions open in the account, however they nest.
pub(super) fn of_account_sub_sessions(service: &ChatService, live: &Live) -> Vec<RunnerStatus> {
    of_account(service, live.host.instance)
        .into_iter()
        .filter(|(live, status)| parent_session(service, live, status).is_some())
        .map(|(_, status)| status)
        .collect()
}

/// How many sub-sessions run in the account: each has a place in its task limit.
pub(crate) fn running_in(service: &ChatService, instance: InstanceId) -> usize {
    let mut open = of_account(service, instance);
    open.retain(|(live, status)| {
        status.ended.is_none() && parent_session(service, live, status).is_some()
    });
    open.len()
}

/// The conversation `session` is in now, among the account's.
fn holding(
    service: &ChatService,
    instance: InstanceId,
    session: &str,
) -> Option<(Arc<Live>, RunnerStatus)> {
    of_account(service, instance)
        .into_iter()
        .find(|(live, status)| sessions_of(live, status).iter().any(|held| held == session))
}

/// The same, without its status.
pub(super) fn running(
    service: &ChatService,
    instance: InstanceId,
    session: &str,
) -> Option<Arc<Live>> {
    holding(service, instance, session).map(|(live, _)| live)
}

/// The conversation a sub-session is one of, while the service runs it.
pub(super) fn parent_of(
    service: &ChatService,
    child: &Live,
    status: &RunnerStatus,
) -> Option<Arc<Live>> {
    let parent = parent_session(service, child, status)?;
    running(service, child.host.instance, &parent)
}

/// The conversation that the sub-session `holder` knows as `id` is under, where that is open and
/// is not `holder` itself; and the sub-session, while that is open too.
pub(super) fn under_another(
    service: &ChatService,
    holder: &Live,
    id: &str,
) -> Option<(Arc<Live>, Option<Arc<Live>>)> {
    let instance = holder.host.instance;
    let open = of_account(service, instance);
    let child = find(&open, id);
    let parent = match child {
        Some((child, status)) => parent_session(service, child, status),
        None => above(service, instance, id),
    };
    let parent = running(service, instance, &parent?)?;
    let child = child.map(|(child, _)| Arc::clone(child));
    (parent.host.id != holder.host.id).then_some((parent, child))
}

/// Whether the service runs a conversation in `session`, in whichever account.
pub(super) fn runs_anywhere(service: &ChatService, session: &str) -> bool {
    let is_it = |live: &Arc<Live>| !live.is_teams() && live.chat().session == session;
    service.lives().iter().any(is_it)
}

/// How deep `live` nests, itself counted: 1 for a conversation of the person's own.
pub(super) fn depth_of(service: &ChatService, live: &Live) -> usize {
    let status = live.runner.status().borrow().clone();
    let mut depth = 1;
    let mut up = parent_session(service, live, &status);
    let mut seen = Vec::new();
    while let Some(session) = up.take() {
        if seen.contains(&session) || depth > MAX_HOPS {
            break;
        }
        depth += 1;
        up = above(service, live.host.instance, &session);
        seen.push(session);
    }
    depth
}

/// The session `live`'s group is known by, as its notes are: that of the conversation at its top,
/// up its parents, by the id `sub_session_id` gives while the service runs them. Where that one is
/// a copy for another account, the group stays the one of the conversation it goes on from.
pub(super) async fn group_of(service: &ChatService, live: &Live) -> Option<String> {
    let instance = live.host.instance;
    let status = live.runner.status().borrow().clone();
    let mut session = sub_session_id(&status);
    let mut up = parent_session(service, live, &status);
    for _ in 0..MAX_HOPS {
        let Some(parent) = up.take() else {
            break;
        };
        if parent == session || !is_session_id(&parent) {
            break;
        }
        up = above(service, instance, &parent);
        session = match holding(service, instance, &parent) {
            Some((_, status)) => sub_session_id(&status),
            None => parent,
        };
    }
    let session = notes::kept_by(service, instance, session).await;
    is_session_id(&session).then_some(session)
}

fn is_session_id(session: &str) -> bool {
    !session.is_empty()
        && session.len() <= MAX_ID_CHARS * 2
        && session
            .chars()
            .all(|char| char.is_ascii_alphanumeric() || char == '_' || char == '-')
}

/// The whole of Claude's words in item `item`, which the item holds only the start of.
pub(super) async fn whole_text(live: &Live, status: &RunnerStatus, item: &str) -> Option<String> {
    let mut text = String::new();
    let mut offset = 0;
    for _ in 0..MAX_REPLY_PAGES {
        let query = ItemTextQuery {
            chat: status.chat.clone(),
            item: item.to_owned(),
            offset,
        };
        let Ok(Some(ItemText::Page(page))) = live.runner.item_text(query).await else {
            return None;
        };
        text.push_str(&page.text);
        match page.next {
            Some(next) => offset = next,
            None => return Some(text),
        }
    }
    Some(text)
}
