//! What is kept of a conversation goes along to the copy it goes on in, told to the windows, to
//! what waits for it and to the shared notes of its group.
//!
//! Each account of the app keeps its own things of a conversation, and a copy made in one takes
//! over what that one keeps. Where the person goes back to another account with it, that one
//! first does for itself what it missed (`catch_up`), so that all it kept of the original goes on
//! from there too.

use std::sync::{Arc, Weak};
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{ApiError, InstanceTarget};
use cm_store::NewConversationCopy;
use jiff::Timestamp;

use super::AccountCopy;
use crate::chat::persist;
use crate::chat::sub_sessions::{handed_over, in_session, named_to_its_notes};
use crate::chat_host::Host;
use crate::chat_host::team_owned::is_teams;
use crate::conversations::{copy_of, index_besides_windows, index_changed, labels_changed};
use crate::daemon::Daemon;

/// How long the account's list may take to say what the original is listed with: longer than one
/// read of it.
const LIST_WAIT: Duration = Duration::from_secs(15);
/// When what failed is tried again.
const AGAIN: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(5),
    Duration::from_secs(30),
];
/// How many copies, each made of the one before in other accounts, an account catches up on.
const MAX_MISSED: usize = 16;

/// What the account's list has a conversation by.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Listed {
    pub(crate) cwd: Option<String>,
    /// Its title, or the first message where it has none.
    pub(crate) title: Option<String>,
    /// The person gave it that in Claude Code.
    pub(crate) is_title_custom: bool,
}

/// Each of `copies` takes over what is kept of the conversation it goes on from, in their order:
/// one may be made of the one before. `known` is what the conversation goes by in its tab, should
/// the account's list not say. Whether all is done: else the next start of the conversation, or
/// of the daemon, goes on with it.
pub(crate) async fn carry_over(
    daemon: &Weak<Daemon>,
    instance: InstanceId,
    copies: &[AccountCopy],
    known: &Listed,
) -> bool {
    for copy in copies {
        let mut waits = AGAIN.into_iter();
        loop {
            let Some(strong) = daemon.upgrade() else {
                return false;
            };
            let Err(error) = hand_over(&strong, instance, copy, known).await else {
                break;
            };
            drop(strong);
            tracing::warn!(%instance, code = %error.code, "what is kept of a conversation did not go along to its copy");
            let Some(wait) = waits.next() else {
                return false;
            };
            tokio::time::sleep(wait).await;
        }
    }
    true
}

async fn hand_over(
    daemon: &Arc<Daemon>,
    instance: InstanceId,
    copy: &AccountCopy,
    known: &Listed,
) -> Result<(), ApiError> {
    let made = copy_of(&daemon.store, instance, &copy.session).await?;
    if made.is_none_or(|made| made.is_anothers) {
        catch_up(daemon, instance, &copy.from).await?;
        let of = listed(daemon, instance, &copy.from).await?;
        let of = of.unwrap_or_else(|| known.clone());
        let new = NewConversationCopy {
            session: copy.session.clone(),
            copied_from: copy.from.clone(),
            cwd: of.cwd,
            title: of.title,
            is_title_custom: of.is_title_custom,
            made_title: copy.made_title.clone(),
        };
        if take_over(daemon, instance, new).await? {
            tracing::info!(%instance, "a conversation goes on in a copy for another account, with all that is kept of it");
        }
    }
    let mut lives = daemon.chat.lives().into_iter();
    if let Some(live) = lives.find(|live| live.host.lock().handing_over.contains(copy)) {
        live.settle(&copy.from);
    }
    handed_over(&daemon.chat, instance, &copy.from, &copy.session).await;
    named_to_its_notes(&daemon.chat, instance, &copy.session).await;
    Ok(())
}

/// Whether it is news to the account that `copy` was made. All that it keeps of the original goes
/// along then, and its windows are told.
async fn take_over(
    daemon: &Arc<Daemon>,
    instance: InstanceId,
    copy: NewConversationCopy,
) -> Result<bool, ApiError> {
    let is_new = daemon
        .store
        .call(move |store| store.copy_conversation(instance, &copy, Timestamp::now()))
        .await?;
    if is_new {
        if let Err(error) = labels_changed(daemon, instance).await {
            tracing::warn!(%instance, code = %error.code, "the windows were not told whose title and pin moved");
        }
        index_changed(daemon, instance);
    }
    Ok(is_new)
}

/// `session` goes on in this account, and may be a copy that only another one made: then what
/// this one keeps of its original, were that deleted since, goes along to it first.
async fn catch_up(
    daemon: &Arc<Daemon>,
    instance: InstanceId,
    session: &str,
) -> Result<(), ApiError> {
    for copy in missed(daemon, instance, session).await?.into_iter().rev() {
        let (original, session) = (copy.copied_from.clone(), copy.session.clone());
        take_over(daemon, instance, copy).await?;
        handed_over(&daemon.chat, instance, &original, &session).await;
    }
    Ok(())
}

/// The copies that led to `session` in other accounts alone, the newest first. None from before
/// one that runs here: its sub-sessions report to it.
async fn missed(
    daemon: &Daemon,
    instance: InstanceId,
    session: &str,
) -> Result<Vec<NewConversationCopy>, ApiError> {
    let runs = |session: &str| {
        let live = in_session(&daemon.chat, instance, session);
        live.is_some_and(|live| live.runner.status().borrow().ended.is_none())
    };
    let mut copies = Vec::<NewConversationCopy>::new();
    let mut session = session.to_owned();
    let mut first: Option<String> = None;
    while copies.len() < MAX_MISSED {
        let copy = match copy_of(&daemon.store, instance, &session).await? {
            Some(copy) if !copy.is_anothers => None,
            Some(copy) => {
                first.clone_from(&copy.notes);
                copy.made_again()
            }
            // One between was deleted with what was known of it. The first of all is still known
            // by its notes.
            None => {
                let first = first.take().filter(|first| *first != session);
                let later = first.zip(copies.last().cloned());
                later.map(|(first, later)| NewConversationCopy {
                    session: session.clone(),
                    copied_from: first,
                    ..later
                })
            }
        };
        let Some(copy) = copy.filter(|copy| !runs(&copy.copied_from)) else {
            break;
        };
        session.clone_from(&copy.copied_from);
        copies.push(copy);
    }
    Ok(copies)
}

/// What `session` is listed with: as the account's list has it, else as it is kept where it is a
/// copy itself; none where neither knows it.
async fn listed(
    daemon: &Daemon,
    instance: InstanceId,
    session: &str,
) -> Result<Option<Listed>, ApiError> {
    let target = InstanceTarget {
        instance: instance.to_string(),
    };
    let found = match tokio::time::timeout(LIST_WAIT, index_besides_windows(daemon, target)).await {
        Ok(Ok(index)) => {
            let mut conversations = index.conversations.into_iter();
            conversations.find(|found| found.session == session)
        }
        Ok(Err(error)) => {
            tracing::warn!(%instance, code = %error.code, "the conversations could not be listed for a copy");
            None
        }
        Err(_) => None,
    };
    if let Some(found) = found {
        return Ok(Some(Listed {
            cwd: Some(found.cwd),
            title: found.title.or(found.prompt),
            is_title_custom: found.is_title_custom,
        }));
    }
    let copy = copy_of(&daemon.store, instance, session).await?;
    Ok(copy.map(|copy| Listed {
        cwd: copy.cwd,
        title: copy.title,
        is_title_custom: copy.is_title_custom,
    }))
}

/// Goes on with what a daemon before this one ended in the middle of, whether anybody opens those
/// conversations again or not: their hosts keep it.
pub(crate) async fn finish(daemon: Weak<Daemon>) {
    let hosts = match daemon.upgrade() {
        Some(daemon) => daemon.chat_hosts.every().await,
        None => return,
    };
    let left = tokio::task::spawn_blocking(move || {
        let mut left = Vec::new();
        for host in hosts {
            if host.provider.is_claude()
                && !is_teams(&host.lock().record)
                && let Some(saved) = persist::load(&host.folder)
                && !saved.copied.is_empty()
            {
                left.push((host, saved.copied));
            }
        }
        left
    });
    for (host, copies) in left.await.unwrap_or_default() {
        let known = Listed {
            cwd: Some(host.cwd.clone()),
            ..Listed::default()
        };
        if carry_over(&daemon, host.instance, &copies, &known).await {
            forget(&host, copies).await;
        }
    }
}

/// `host`, in which nothing runs any more, keeps `done` no longer.
async fn forget(host: &Arc<Host>, done: Vec<AccountCopy>) {
    let _saving = host.saving.lock().await;
    if host.lock().is_removed {
        return;
    }
    let folder = host.folder.clone();
    let written = tokio::task::spawn_blocking(move || match persist::load(&folder) {
        Some(mut saved) if saved.copied == done => {
            saved.copied.clear();
            persist::save(&folder, &saved)
        }
        _ => Ok(()),
    });
    if !matches!(written.await, Ok(Ok(()))) {
        tracing::warn!(host = %host.id, "a copy that got all is still kept as one on its way");
    }
}
