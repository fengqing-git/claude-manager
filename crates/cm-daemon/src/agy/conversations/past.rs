//! What was said in a conversation while the app did not have it open, as in a terminal: read from
//! agy into what is kept of it here, so that whoever looks at it, or takes it up again, has all of
//! it. While the app has one open its runner keeps it, and nothing here touches it.

use std::sync::Arc;
use std::time::Duration;

use cm_chat::agy::AgySaid;
use cm_chat::agy::past::{AgyPastReader, AgyTimes};
use cm_instance::{AgyPastKnown, AgyPastRead, AgyStep, AgyTold};
use cm_model::InstanceId;
use cm_proto::{ApiError, ErrorCode, ProviderProblem};
use jiff::Timestamp;
use serde_json::Value;
use tokio::time::Instant;

use super::{askable, copies, installed};
use crate::agy::ready::signed_out;
use crate::agy::{AGY, refusal};
use crate::chat::agy::kept::{self, Keeper};
use crate::daemon::Daemon;
use crate::errors::internal;
use crate::providers::accounts::ProviderAccounts;

/// How long nobody may have said anything in one before it is read with nobody waiting for it: who
/// types in a terminal goes on.
const SETTLED: Duration = Duration::from_secs(120);
/// Of those that somebody spoke in outside the app, how many are kept without anybody looking.
const MOST: usize = 50;
/// What agy tells of one that nobody spoke in, too.
const SETTINGS: [&str; 5] = [
    "available_commands_update",
    "config_option_update",
    "current_mode_update",
    "session_info_update",
    "usage_update",
];
/// Between two of these, however quick the one before was.
const REST: Duration = Duration::from_secs(2);

/// Makes what is kept of `conversation` as new as what agy has: written once this returns. An error
/// leaves it as it was. It takes a running Linux, and starts none.
pub(super) async fn take_in(
    daemon: &Daemon,
    id: InstanceId,
    conversation: &str,
) -> Result<(), ApiError> {
    let held = daemon.conversation_index.agy.of(id);
    let _alone = held.past.lock().await;
    let is_ours = || daemon.chat.live_session(id, conversation).is_some();
    if is_ours() {
        return Ok(());
    }
    let Some(account) = askable(daemon, id) else {
        return Err(why_not(daemon, id));
    };
    let folder = daemon.paths.instance_dir(id);
    let (whole_at, too_long) = blocking({
        let (folder, conversation) = (folder.clone(), conversation.to_owned());
        move || {
            let whole_at = copies::whole_at(&folder, &conversation);
            (whole_at, copies::too_long(&folder, &conversation))
        }
    })
    .await?;
    let known = AgyPastKnown {
        stamp: whole_at.as_deref(),
        too_long: too_long.as_deref(),
    };
    let stamp = match account.agy_past(conversation, known).await? {
        AgyPastRead::Same => return Ok(()),
        AgyPastRead::Missing => return Err(missing(id)),
        AgyPastRead::TooLong { stamp } => {
            tracing::warn!(instance = %id, "a conversation with agy is too long to be kept");
            let conversation = conversation.to_owned();
            let noted = blocking(move || copies::note_too_long(&folder, &conversation, &stamp));
            if let Err(error) = noted.await? {
                tracing::warn!(instance = %id, kind = ?error.kind(), "could not note that a conversation is too long");
            }
            let words = "there is too much of the conversation";
            let error = refusal(ErrorCode::ProviderFailed, words, &id.to_string());
            return Err(error.with_param("reason", "tooLong"));
        }
        AgyPastRead::Told { told, steps, stamp } => {
            let is_something = is_something(&told, &steps);
            let read = blocking({
                let (folder, conversation) = (folder.clone(), conversation.to_owned());
                move || {
                    let known = kept::known(&folder, &conversation);
                    let read = read(&told, &steps, &known.said);
                    (known, read)
                }
            });
            let (known, read) = read.await?;
            // Somebody may have opened it here meanwhile.
            if is_ours() {
                return Ok(());
            }
            if read.past.turns.is_empty() {
                if !is_something {
                    return Ok(());
                }
                // Another agy may tell it in another way. What is kept is not all there is.
                let words = "nothing of what agy told of the conversation could be read";
                return Err(refusal(ErrorCode::ProviderFailed, words, &id.to_string()));
            }
            let new = read.said.iter().filter(|said| !known.said.contains(said));
            let new: Vec<AgySaid> = new.cloned().collect();
            let keeper = Keeper::new(folder.clone(), Some(conversation), known);
            keeper.say(new).await;
            keeper.begin(read.past.clone()).await;
            let is_written = blocking({
                let (folder, conversation) = (folder.clone(), conversation.to_owned());
                let past = kept::without_keys_in(read.past);
                move || kept::past(&folder, &conversation) == Some(past)
            });
            if !is_written.await? {
                return Err(ApiError::internal("a conversation could not be kept"));
            }
            stamp
        }
    };
    let conversation = conversation.to_owned();
    let noted = blocking(move || copies::note_stamp(&folder, &conversation, &stamp)).await?;
    // It is read once more then.
    if let Err(error) = noted {
        tracing::warn!(instance = %id, kind = ?error.kind(), "could not note how far a kept conversation goes");
    }
    Ok(())
}

/// Whether agy told of anything that was said, and not only how things are set.
fn is_something(told: &AgyTold, steps: &[AgyStep]) -> bool {
    let is_set = |update: &Value| {
        let kind = update["update"]["sessionUpdate"].as_str();
        kind.is_some_and(|kind| SETTINGS.contains(&kind))
    };
    steps.iter().any(|step| step.is_persons) || told.updates().any(|update| !is_set(&update))
}

/// The same, for whoever waits no longer than `patience`; it goes on without them.
pub(crate) async fn take_in_within(
    daemon: &Arc<Daemon>,
    id: InstanceId,
    conversation: &str,
    patience: Duration,
) -> Result<(), ApiError> {
    let (daemon, conversation) = (Arc::clone(daemon), conversation.to_owned());
    let reading = tokio::spawn(async move {
        let shutdown = daemon.shutdown.clone();
        let taking = take_in(&daemon, id, &conversation);
        let taken = shutdown.run_until_cancelled(taking).await;
        taken.unwrap_or_else(|| Err(ApiError::internal("the daemon is stopping")))
    });
    match tokio::time::timeout(patience, reading).await {
        Ok(Ok(taken)) => taken,
        Ok(Err(error)) => Err(internal("reading a conversation stopped", &error)),
        Err(_) => {
            let words = "agy did not tell of the conversation in time";
            Err(ApiError::new(ErrorCode::GuestUnreachable, words))
        }
    }
}

/// One of the list that may be newer than its copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Stale {
    pub(super) conversation: String,
    pub(super) stamp: String,
    pub(super) updated_at: Timestamp,
}

/// Those of `listed` that are to be kept anew, the last spoken in first.
pub(super) async fn stale(
    daemon: &Daemon,
    id: InstanceId,
    mut listed: Vec<Stale>,
) -> Result<Vec<Stale>, ApiError> {
    let folder = daemon.paths.instance_dir(id);
    blocking(move || {
        listed.sort_by_key(|one| std::cmp::Reverse(one.updated_at));
        listed.truncate(MOST);
        listed.retain(|one| copies::is_new(&folder, &one.conversation, &one.stamp));
        listed
    })
    .await
}

/// Takes those out of `waiting` that nobody has said anything in for a while.
pub(super) fn settled(waiting: &mut Vec<Stale>, now: Timestamp) -> Vec<Stale> {
    let is_settled = |one: &Stale| {
        let since = now.duration_since(one.updated_at);
        since >= jiff::SignedDuration::try_from(SETTLED).unwrap_or(jiff::SignedDuration::ZERO)
    };
    let (settled, others) = std::mem::take(waiting).into_iter().partition(is_settled);
    *waiting = others;
    settled
}

/// Keeps them one after the other: agy starts for each.
pub(super) async fn take_in_all(daemon: Arc<Daemon>, id: InstanceId, all: Vec<Stale>) {
    let shutdown = daemon.shutdown.clone();
    let taking = async {
        for one in all {
            let began = Instant::now();
            if let Err(error) = take_in(&daemon, id, &one.conversation).await {
                tracing::debug!(instance = %id, code = %error.code, reason = %error.message, "a conversation with agy was not kept");
                if askable(&daemon, id).is_none() {
                    return;
                }
            }
            // As long as it took, so that agy never has the account's Linux for itself.
            tokio::time::sleep(began.elapsed().max(REST)).await;
        }
    };
    shutdown.run_until_cancelled(taking).await;
}

fn read(told: &AgyTold, steps: &[AgyStep], said: &[AgySaid]) -> cm_chat::agy::past::AgyPastRead {
    let mut times = AgyTimes::default();
    for step in steps {
        if let Ok(at) = step.at.parse::<Timestamp>() {
            times.note(step.number, at, step.is_persons);
        }
    }
    let mut reader = AgyPastReader::new(&[]);
    for update in told.updates() {
        reader.take(&update);
    }
    reader.finish(said, times)
}

/// What keeps agy from being asked.
pub(super) fn why_not(daemon: &Daemon, id: InstanceId) -> ApiError {
    if installed(daemon, id).is_none() {
        return ApiError::new(ErrorCode::InstanceNotRunning, "Linux is not running");
    }
    let account = id.to_string();
    let problem = daemon.agy.status(id).and_then(|status| status.problem);
    if matches!(problem, Some(ProviderProblem::Suspended { .. })) {
        let words = "Google switched agy off for whoever is signed in";
        return refusal(ErrorCode::ProviderSuspended, words, &account);
    }
    signed_out(&account)
}

pub(super) fn missing(id: InstanceId) -> ApiError {
    let words = format!("{} does not have the conversation", AGY.name());
    refusal(
        ErrorCode::ProviderConversationMissing,
        &words,
        &id.to_string(),
    )
}

pub(super) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| internal("reading a conversation stopped", &error))
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    #[test]
    fn what_nobody_here_can_read_is_not_nothing() {
        let of = |kinds: &[&str]| {
            let updates = kinds.iter();
            let updates = updates.map(|kind| json!({ "update": { "sessionUpdate": kind } }));
            is_something(&AgyTold::of(updates), &[])
        };
        assert!(!of(&[]) && !of(&SETTINGS));
        assert!(of(&["agent_message_chunk"]) && of(&["usage_update", "told_another_way"]));
        let step = |is_persons| AgyStep {
            number: 0,
            at: "2026-12-31T08:00:00Z".to_owned(),
            is_persons,
        };
        let nothing = AgyTold::of([]);
        assert!(is_something(&nothing, &[step(true)]) && !is_something(&nothing, &[step(false)]));
    }

    #[test]
    fn who_types_in_a_terminal_is_let_be() {
        let now: Timestamp = "2026-12-31T08:00:00Z".parse().unwrap();
        let one = |name: &str, seconds: i64| Stale {
            conversation: name.to_owned(),
            stamp: String::new(),
            updated_at: now - jiff::SignedDuration::from_secs(seconds),
        };
        // One whose clock is ahead is as one that was just spoken in.
        let mut waiting = vec![one("typing", 5), one("ahead", -30), one("left", 121)];
        assert_eq!(settled(&mut waiting, now), [one("left", 121)]);
        assert_eq!(waiting, [one("typing", 5), one("ahead", -30)]);
        let later = now + jiff::SignedDuration::from_secs(200);
        assert_eq!(settled(&mut waiting, later).len(), 2);
        assert!(waiting.is_empty());
    }
}
