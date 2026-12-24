//! What an account's conversations keep for a used-up limit, for the notice that it is over
//! (`crate::desk_notices`). One that stands idle ends long before its limit does: what it kept is
//! then in its host's `conversation.json` until the person goes on with it, and counts all the
//! same.

use std::cmp::Reverse;
use std::sync::Arc;
use std::time::Duration;

use cm_proto::chat::{ChatRef, ClaudeEngine, InstanceId, Timestamp};

use super::persist::{self, SavedConversation};
use super::plugin_chats::is_plugins;
use super::runner::config::LaunchChoice;
use super::service::{ChatService, Live};
use crate::chat_host::team_owned::is_teams;
use crate::chat_host::{ChatHosts, Host};

/// The files are small: a disk that takes longer than this does not answer.
const READ_WAIT: Duration = Duration::from_secs(3);

/// Where the notice leads, the first there is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    Open,
    Ended,
    /// A fork that ended before its plugin named it: only its own tab knows it by what it goes by.
    Unnamed,
}

/// The messages one conversation keeps.
struct Kept {
    host: Arc<Host>,
    chat: ChatRef,
    count: u32,
    place: Place,
    used_at: Timestamp,
}

impl ChatService {
    /// The account's conversations with messages kept for its `window`, used up until now, and
    /// how many each has: the open ones, then those that ended, of either the one used last
    /// first. Those on its second sign-in keep theirs for limits of that one's;
    /// `is_desktop_second`: 桌面版's sign-in is one, as far as is known.
    pub(crate) async fn kept_for_window(
        &self,
        instance: InstanceId,
        window: &str,
        is_desktop_second: bool,
    ) -> Vec<(ChatRef, u32)> {
        let hosts = &self.surroundings.hosts;
        let mut kept = in_time(by_ended(hosts, instance, window, is_desktop_second)).await;
        // Looked at after the files: one taken up again meanwhile runs before it is open here, so
        // that its messages never count twice.
        let lives = self.lives();
        kept.retain(|ended| {
            let is_open = lives.iter().any(|live| live.host.id == ended.host.id);
            !is_open && hosts.running(&ended.chat.session).is_empty()
        });
        kept.extend(
            lives
                .iter()
                .filter_map(|live| by_open(live, instance, window)),
        );
        kept.sort_by_key(|kept| (kept.place, Reverse(kept.used_at)));
        kept.into_iter()
            .map(|kept| (kept.chat, kept.count))
            .collect()
    }
}

/// What `reading` found, or nothing when the disk does not answer: the notice goes out without.
async fn in_time<T: Default>(reading: impl Future<Output = T>) -> T {
    let read = tokio::time::timeout(READ_WAIT, reading).await;
    read.unwrap_or_else(|_| {
        tracing::warn!("what ended conversations keep could not be read in time");
        T::default()
    })
}

fn by_open(live: &Live, instance: InstanceId, window: &str) -> Option<Kept> {
    if live.host.is_second_sign_in() {
        return None;
    }
    let status = live.runner.status();
    let status = status.borrow();
    let kept = status.kept.as_ref()?;
    let is_of_it = is_for(kept.window.as_deref(), window) && status.chat.instance == instance;
    is_of_it.then(|| Kept {
        host: Arc::clone(&live.host),
        chat: status.chat.clone(),
        count: kept.count,
        place: Place::Open,
        used_at: status.updated_at,
    })
}

async fn by_ended(
    hosts: &ChatHosts,
    instance: InstanceId,
    window: &str,
    is_desktop_second: bool,
) -> Vec<Kept> {
    let all = hosts.every().await;
    let account = cm_model::InstanceId::from(instance.as_uuid());
    let ended: Vec<Arc<Host>> = all
        .iter()
        .filter(|host| host.instance == account && may_keep(host))
        .cloned()
        .collect();
    let window = window.to_owned();
    // In one go and with nothing locked: there may be hundreds.
    let reading = tokio::task::spawn_blocking(move || {
        let kept_in = |host: Arc<Host>| {
            let saved = persist::load(&host.folder)?;
            let count = count_in(&saved, &window, is_desktop_second)?;
            Kept::of_ended(host, &saved, count)
        };
        ended.into_iter().filter_map(kept_in).collect::<Vec<Kept>>()
    });
    let mut kept = reading.await.unwrap_or_default();
    kept.retain(|one| ran_it_last(one, &all));
    kept
}

/// Whether `host` ended with a conversation of the person's own on the account's own sign-in, as
/// far as it knows: only its file does once the daemon started anew.
fn may_keep(host: &Host) -> bool {
    let state = host.lock();
    let is_over = state.ended.is_some() && !state.is_removed;
    let is_persons = !is_teams(&state.record) && !is_plugins(&state.record);
    is_over && is_persons && !host.is_second_sign_in()
}

impl Kept {
    fn of_ended(host: Arc<Host>, saved: &SavedConversation, count: u32) -> Option<Self> {
        let ran = host.lock().chat.clone();
        let chat = match ran {
            Some(chat) => chat,
            None => ChatRef {
                instance: InstanceId::from(host.instance.as_uuid()),
                session: saved.chats.last()?.clone(),
            },
        };
        let is_named = saved.chats.contains(&chat.session);
        Some(Self {
            host,
            chat,
            count,
            place: if is_named {
                Place::Ended
            } else {
                Place::Unnamed
            },
            used_at: saved.updated_at,
        })
    }
}

/// Whether no other host, whosever it is, ended with the conversation after this one did: its
/// messages went along there, or were left behind.
fn ran_it_last(kept: &Kept, all: &[Arc<Host>]) -> bool {
    let own = (kept.host.lock().ended_at, kept.host.created_at);
    !all.iter().any(|other| {
        let state = other.lock();
        state.is_of(&kept.chat.session) && (state.ended_at, other.created_at) > own
    })
}

/// How many messages `saved` keeps for `window`, counted as an open conversation counts its own.
fn count_in(saved: &SavedConversation, window: &str, is_desktop_second: bool) -> Option<u32> {
    let limit = saved.limit.as_ref()?;
    let launch = &saved.launch;
    // Though a tab shows it, nobody but the plugin said anything in it.
    let is_still_a_plugins = launch
        .plugin
        .as_ref()
        .is_some_and(|plugin| !plugin.is_taken_over);
    let is_of_it = is_for(limit.window.as_deref(), window)
        && ran_on_own_sign_in(launch, is_desktop_second)
        && !is_still_a_plugins;
    let count = u32::try_from(saved.queue.len()).unwrap_or(u32::MAX);
    (is_of_it && count > 0).then_some(count)
}

/// Whether a limit is the one on `window`; one that did not say its window may be.
fn is_for(named: Option<&str>, window: &str) -> bool {
    named.is_none_or(|named| named == window)
}

/// Whether it last ran with the sign-in whose limits the account's readings tell of. One that does
/// not say is left out: its messages may wait for the other's, which is not over.
fn ran_on_own_sign_in(launch: &LaunchChoice, is_desktop_second: bool) -> bool {
    match launch.last_engine.or(launch.engine) {
        Some(ClaudeEngine::Cli) => true,
        Some(ClaudeEngine::Desktop) => !is_desktop_second,
        None => false,
    }
}

#[cfg(test)]
#[path = "kept_messages_tests.rs"]
mod tests;
