//! Conversation sync (`docs/conversation-sync.md`): the one-time switch-on for accounts that
//! existed before it, where a conversation is open, which account started it, how each
//! account's sync is doing, and each account's conversation list.

mod delete;
mod directory;
mod in_desktop;
mod index;
mod labels;
mod projects;
mod removal;
mod status;

pub(crate) use delete::delete;
pub(crate) use in_desktop::continue_in_desktop;
pub(crate) use index::{
    Indexes, arrange_projects, follow, index, index_besides_windows, index_for_lists,
    index_for_titles, link, pause_host_reads,
};
pub(crate) use labels::{labels, pin, rename};
pub(crate) use projects::ProjectCounts;
pub(crate) use status::status;

use std::collections::{HashMap, HashSet};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Duration;

use cm_conversations::Registered;
use cm_model::InstanceId;
use cm_proto::{
    ApiError, ConversationOrigin, ConversationOriginsQuery, ConversationTarget, MAX_ORIGIN_QUERY,
    OpenConversation,
};
use cm_store::{Store, StoreError};
use futures::future::join_all;
use tokio::time::Instant;

use crate::daemon::Daemon;

/// How long one account may take to say what it has open.
const ASK_LIMIT: Duration = Duration::from_secs(5);
/// `conversations.inUse` answers with what is known by then: the window that asks goes on after
/// 4 s as if the conversation were open nowhere (`CHECK_TIMEOUT_MS` in `useContinueSession.ts`).
const ANSWER_WITHIN: Duration = Duration::from_secs(3);
/// How long a conversation whose tab was closed a moment ago is given to end before its account
/// is asked; one still there then is open there.
const LEAVE_WAIT: Duration = Duration::from_secs(2);
/// Registrations read from this computer's `~/.claude/sessions`; more cannot be told apart.
const MAX_REGISTRATIONS: usize = 1000;
const MAX_REGISTRATION_BYTES: u64 = 64 * 1024;
/// The end of an origin log that is read; older lines beyond it are not.
const MAX_ORIGIN_LOG_BYTES: u64 = 8 * 1024 * 1024;

/// Turns conversation sync on for every existing account, once: from this version on it is
/// the default, and accounts made before were never asked.
pub(crate) fn upgrade(store: &mut Store) -> Result<(), StoreError> {
    let mut preferences = store.load_preferences()?;
    if preferences.conversation_sync_upgraded {
        return Ok(());
    }
    let instances = store.list_instances()?;
    // A new install has nothing that changed to tell about.
    if instances.is_empty() {
        preferences.conversation_sync_introduced = true;
    }
    for mut instance in instances {
        if !instance.sync_host_sessions {
            instance.sync_host_sessions = true;
            store.update_instance(&instance)?;
        }
    }
    preferences.conversation_sync_upgraded = true;
    store.save_preferences(&preferences)
}

/// `conversations.inUse`.
pub(crate) async fn in_use(
    daemon: &Daemon,
    target: ConversationTarget,
) -> Result<Vec<OpenConversation>, ApiError> {
    if !is_session(&target.session) {
        return Err(
            ApiError::invalid_request("not a conversation id").with_param("session", "invalid")
        );
    }
    let session = target.session.to_ascii_lowercase();
    let deadline = Instant::now() + ANSWER_WITHIN;
    // Claude Desktop has it some seconds before its Claude Code says so in Linux. Read before
    // Linux is asked: once it is not on its way any more, Linux says that it is there.
    let taking = daemon.chat.desktops_taking_up(&session);
    let here = async {
        let session = session.clone();
        let home = daemon.mcp.home().to_owned();
        let read = tokio::task::spawn_blocking(move || open_here(&home, &session));
        let read = tokio::time::timeout_at(deadline, read).await;
        read.ok()
            .and_then(Result::ok)
            .and_then(Result::ok)
            .unwrap_or_default()
    };
    let asks = daemon
        .instances
        .all_with_ids()
        .into_iter()
        .map(|(id, handle)| {
            let session = session.clone();
            let leaving = daemon.chat_hosts.leaving(id, &session);
            async move {
                let account = handle.account()?;
                let ended = leaving.iter().map(|host| host.until_claude_ended());
                let _ = tokio::time::timeout(LEAVE_WAIT, join_all(ended)).await;
                let open = tokio::time::timeout_at(deadline, account.open_conversations())
                    .await
                    .ok()?;
                let found: Vec<(bool, bool)> = open
                    .iter()
                    .filter(|open| open.session == session)
                    .map(|open| (open.busy, open.desktop))
                    .collect();
                (!found.is_empty()).then(|| OpenConversation {
                    instance: Some(id),
                    busy: found.iter().any(|(busy, _)| *busy),
                    desktop: found.iter().any(|(_, desktop)| *desktop),
                })
            }
        });
    let (here, there) = tokio::join!(here, join_all(asks));
    let mut places: Vec<OpenConversation> = here
        .into_iter()
        .map(|busy| OpenConversation {
            instance: None,
            busy,
            desktop: false,
        })
        .chain(there.into_iter().flatten())
        .collect();
    for id in taking {
        match places.iter_mut().find(|place| place.instance == Some(id)) {
            Some(place) => place.desktop = true,
            None => places.push(OpenConversation {
                instance: Some(id),
                busy: false,
                desktop: true,
            }),
        }
    }
    Ok(places)
}

/// Whether this computer's own Claude Code has the conversation open, once per live process;
/// an error when that cannot be told. `home` is the one the daemon reads the conversations'
/// records in (`Options::home`), so its registrations are the same Claude Code's.
pub(crate) fn open_here(home: &Path, session: &str) -> io::Result<Vec<bool>> {
    let mut open = Vec::new();
    for found in registrations(&home.join(".claude").join("sessions"))? {
        if found.session != session {
            continue;
        }
        if cm_platform::ProcessIdentity::of(found.pid)?.is_some() {
            open.push(found.busy);
        }
    }
    Ok(open)
}

/// Every conversation this computer's own Claude Code has open, by session in lower case; an
/// error when that cannot be told. `home` as for [`open_here`].
pub(crate) fn sessions_open_here(home: &Path) -> io::Result<HashSet<String>> {
    let mut open = HashSet::new();
    for found in registrations(&home.join(".claude").join("sessions"))? {
        if cm_platform::ProcessIdentity::of(found.pid)?.is_some() {
            open.insert(found.session.to_ascii_lowercase());
        }
    }
    Ok(open)
}

/// Claude Code's registrations in `folder`. Files that are not registrations are skipped; a
/// folder or file that cannot be read, or more files than are looked at, is an error.
fn registrations(folder: &Path) -> io::Result<Vec<Registered>> {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut found = Vec::new();
    let mut looked_at = 0;
    for entry in entries {
        let entry = entry?;
        if !entry.file_name().to_string_lossy().ends_with(".json") {
            continue;
        }
        looked_at += 1;
        if looked_at > MAX_REGISTRATIONS {
            return Err(io::Error::other("too many registrations to tell"));
        }
        let file = match std::fs::File::open(entry.path()) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        let mut bytes = Vec::new();
        file.take(MAX_REGISTRATION_BYTES).read_to_end(&mut bytes)?;
        found.extend(cm_conversations::registered(&bytes));
    }
    Ok(found)
}

/// `conversations.origins`.
pub(crate) async fn origins(
    daemon: &Daemon,
    query: ConversationOriginsQuery,
) -> Result<Vec<ConversationOrigin>, ApiError> {
    if query.sessions.len() > MAX_ORIGIN_QUERY {
        return Err(
            ApiError::invalid_request("too many conversations").with_param("sessions", "tooMany")
        );
    }
    let instances = daemon.paths.instances_dir();
    let ids: Vec<InstanceId> = daemon
        .instances
        .all_with_ids()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    let hidden = daemon.chat.hidden.all();
    let wanted: Vec<String> = query
        .sessions
        .into_iter()
        .filter(|session| !hidden.contains(session))
        .collect();
    tokio::task::spawn_blocking(move || {
        let mut started: HashMap<String, InstanceId> = HashMap::new();
        for id in ids {
            let log = instances
                .join(id.to_string())
                .join("conversation-origins.jsonl");
            for origin in read_origins(&log) {
                started.entry(origin.session).or_insert(id);
            }
        }
        wanted
            .into_iter()
            .filter_map(|session| {
                let instance = *started.get(&session)?;
                Some(ConversationOrigin { session, instance })
            })
            .collect()
    })
    .await
    .map_err(|_| ApiError::internal("the conversation origins could not be read"))
}

/// The origins recorded in one account's log, from its last [`MAX_ORIGIN_LOG_BYTES`].
fn read_origins(log: &Path) -> Vec<cm_conversations::Origin> {
    let Ok(mut file) = std::fs::File::open(log) else {
        return Vec::new();
    };
    let length = file.metadata().map_or(0, |metadata| metadata.len());
    let start = length.saturating_sub(MAX_ORIGIN_LOG_BYTES);
    if file.seek(SeekFrom::Start(start)).is_err() {
        return Vec::new();
    }
    let mut text = Vec::new();
    if file
        .take(MAX_ORIGIN_LOG_BYTES)
        .read_to_end(&mut text)
        .is_err()
    {
        return Vec::new();
    }
    // A cut first line is not a whole record.
    let lines = text
        .split(|byte| *byte == b'\n')
        .skip(usize::from(start > 0));
    lines
        .filter_map(|line| serde_json::from_slice::<cm_conversations::Origin>(line).ok())
        .filter(|origin| is_session(&origin.session))
        .collect()
}

fn is_session(id: &str) -> bool {
    cm_conversations::session_of(&format!("{id}.jsonl")).is_some()
}

#[cfg(test)]
mod tests;
