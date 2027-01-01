//! A conversation made of the beginning of another: what goes back to a message, or goes on from
//! an answer, goes on in one of these. The other stays as it is, and may be open here meanwhile.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use cm_chat::agy::AgySaid;
use cm_instance::{AgyForkUntil, AgyForked};
use cm_model::InstanceId;
use cm_proto::{ApiError, ErrorCode};
use cm_store::ProviderConversation;
use jiff::Timestamp;
use tokio::sync::oneshot;

use super::past::{blocking, missing, why_not};
use super::{AGY, askable, delete, noted};
use crate::agy::refusal;
use crate::chat::agy::kept::{self, Keeper, Known};
use crate::daemon::Daemon;
use crate::errors::internal;

/// Where one ends that is made of the beginning of another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Until {
    /// The last step it has.
    pub(crate) step: u64,
    /// The message that comes next in the other, by its item's id.
    pub(crate) before: String,
}

/// How far the clocks of Linux and of this computer may be apart, with the time a turn takes to
/// be written down.
const CLOCKS: Duration = Duration::from_secs(10);
/// How long whoever asked is let wait: a page gives up after half a minute, and nobody hears of
/// that. Linux may take longer.
const PATIENCE: Duration = Duration::from_secs(28);

/// Copies `conversation` as [`fork`] does. A copy that nobody waits for any more is taken back:
/// nobody would know what it is doing in the list.
pub(crate) async fn fork_in_time(
    daemon: &Arc<Daemon>,
    id: InstanceId,
    conversation: &str,
    until: Option<Until>,
) -> Result<String, ApiError> {
    let (tell, told) = oneshot::channel();
    let (daemon, conversation) = (Arc::clone(daemon), conversation.to_owned());
    tokio::spawn(async move {
        let made = fork(&daemon, id, &conversation, until).await;
        if let Err(Ok(made)) = tell.send(made) {
            tracing::info!(instance = %id, "a copy of a conversation with agy came too late");
            match delete(&daemon, id, &made, false).await {
                // The list had it already.
                Ok(_) => crate::conversations::index_changed(&daemon, id),
                Err(error) => {
                    tracing::warn!(instance = %id, code = %error.code, reason = %error.message, "a copy that nobody waits for is left");
                }
            }
        }
    });
    match tokio::time::timeout(PATIENCE, told).await {
        Ok(Ok(made)) => made,
        Ok(Err(error)) => Err(internal("copying a conversation stopped", &error)),
        Err(_) => {
            let words = "agy did not copy the conversation in time";
            Err(ApiError::new(ErrorCode::Busy, words))
        }
    }
}

/// Copies `conversation`, all of it or `until` a message; what it is called then. What only this
/// computer keeps of it goes along: when each message was sent, and its pictures.
async fn fork(
    daemon: &Daemon,
    id: InstanceId,
    conversation: &str,
    until: Option<Until>,
) -> Result<String, ApiError> {
    let held = daemon.conversation_index.agy.of(id);
    // Whoever reads what was said in the new one would name its messages anew.
    let _alone = held.past.lock().await;
    let Some(account) = askable(daemon, id) else {
        return Err(why_not(daemon, id));
    };
    let folder = daemon.paths.instance_dir(id);
    let known = blocking({
        let (folder, conversation) = (folder.clone(), conversation.to_owned());
        move || kept::known(&folder, &conversation)
    })
    .await?;
    let mut listed = noted(daemon, id).await?.into_iter();
    let listed = listed.find(|one| one.conversation == conversation);
    let cwd = known
        .cwd
        .or_else(|| listed.as_ref().map(|one| one.cwd.clone()))
        .ok_or_else(|| missing(id))?;
    let upto = until.as_ref().map(|until| AgyForkUntil {
        step: until.step,
        by: seen_by(&known.said, until),
    });
    let forking = account.fork_agy_conversation(conversation, &cwd, upto);
    let made = match forking.await? {
        AgyForked::Made(made) => made,
        AgyForked::InTerminal => {
            let words = "agy has the conversation open in a terminal";
            let error = ApiError::new(ErrorCode::ConversationInUse, words);
            return Err(error.with_param("place", "terminal"));
        }
        AgyForked::Missing => return Err(missing(id)),
        AgyForked::Changed => {
            // Whoever opens it again sees what is there now.
            let words = "somebody went on with the conversation from an earlier message";
            let error = refusal(ErrorCode::Conflict, words, &id.to_string());
            return Err(error.with_param("reason", "conversationChanged"));
        }
    };
    let said = said_until(known.said, until.as_ref());
    carry(&folder, conversation, &made, &cwd, said).await;
    list(daemon, id, &made, cwd, listed).await;
    Ok(made)
}

/// The list has the copy at once, as it has the other: whoever opens it is told whose it is.
async fn list(
    daemon: &Daemon,
    id: InstanceId,
    made: &str,
    cwd: String,
    other: Option<ProviderConversation>,
) {
    let (title, preview) = other
        .map(|one| (one.title, one.preview))
        .unwrap_or_default();
    let now = Timestamp::now();
    let copy = ProviderConversation {
        conversation: made.to_owned(),
        provider: AGY,
        cwd,
        title,
        preview,
        is_headless: false,
        created_at: now,
        updated_at: now,
    };
    let noting = daemon
        .store
        .call(move |store| store.note_provider_conversation(id, &copy));
    match noting.await {
        Ok(()) => crate::conversations::index_changed(daemon, id),
        Err(error) => {
            tracing::warn!(instance = %id, code = %error.code, "a copy of a conversation with agy could not be put into the list");
        }
    }
}

/// By when the last step before the message was there, in seconds since 1970, with what the clocks
/// may be apart: the turn before it was over, or it was said. `None` where nobody kept that.
fn seen_by(said: &[AgySaid], until: &Until) -> Option<i64> {
    let next = said.iter().position(|one| one.id == until.before)?;
    // One that joined a turn says nothing of its end.
    let mut before = said.get(..next)?.iter().rev();
    let before = before.find(|one| !one.is_joined && !one.is_unheard)?;
    let at = before.turn.as_ref()?.ended_at.max(said.get(next)?.at);
    let clocks = i64::try_from(CLOCKS.as_secs()).ok()?;
    Some(at.as_second() + 1 + clocks)
}

fn said_until(mut said: Vec<AgySaid>, until: Option<&Until>) -> Vec<AgySaid> {
    let next = until.and_then(|until| said.iter().position(|one| one.id == until.before));
    if let Some(next) = next {
        said.truncate(next);
    }
    said
}

async fn carry(folder: &Path, from: &str, to: &str, cwd: &str, said: Vec<AgySaid>) {
    let kept = Keeper::new(folder.to_owned(), Some(to), Known::default()).made_from(from);
    kept.name(to, cwd).await;
    kept.say(said).await;
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    #[test]
    fn only_what_was_said_before_goes_along() {
        let one = |id: &str| -> AgySaid {
            let said = json!({ "id": id, "at": "2026-12-31T07:14:25Z", "print": id });
            serde_json::from_value(said).unwrap()
        };
        let said = vec![one("a"), one("b"), one("c")];
        let until = |before: &str| Until {
            step: 3,
            before: before.to_owned(),
        };
        let of = |until: Option<&Until>| {
            let said = said_until(said.clone(), until).into_iter();
            said.map(|one| one.id).collect::<Vec<_>>()
        };
        assert_eq!(of(Some(&until("b"))), ["a"]);
        assert_eq!(of(Some(&until("a"))), [""; 0]);
        assert_eq!(of(None), ["a", "b", "c"]);
        // Said in a terminal, and never kept: agy tells of it itself.
        assert_eq!(of(Some(&until("asked-9"))), ["a", "b", "c"]);
    }

    /// A message that waited for its turn was said before the step that it stands behind.
    #[test]
    fn the_step_before_a_message_was_there_when_the_turn_was_over() {
        let one = |id: &str, at: &str, ended_at: Option<&str>| -> AgySaid {
            let mut said = json!({ "id": id, "at": at, "print": id });
            if let Some(ended_at) = ended_at {
                said["turn"] = json!({ "endedAt": ended_at, "reason": "done" });
            }
            serde_json::from_value(said).unwrap()
        };
        let said = [
            one("a", "2026-12-31T07:00:00Z", Some("2026-12-31T07:09:00Z")),
            one(
                "waited",
                "2026-12-31T07:01:00Z",
                Some("2026-12-31T07:10:00Z"),
            ),
            one("later", "2026-12-31T07:20:00Z", None),
            one("last", "2026-12-31T07:30:00Z", None),
        ];
        let by = |before: &str| {
            let before = before.to_owned();
            let by = seen_by(&said, &Until { step: 3, before })?;
            Some(Timestamp::from_second(by).unwrap().to_string())
        };
        assert_eq!(by("waited").as_deref(), Some("2026-12-31T07:09:11Z"));
        assert_eq!(by("later").as_deref(), Some("2026-12-31T07:20:11Z"));
        // Nobody knows when the turn before was over, or what was before.
        for unknown in ["last", "a", "asked-9"] {
            assert_eq!(by(unknown), None);
        }
        // One that went into the turn before has no end of its own.
        let mut joined = one("joined", "2026-12-31T07:09:30Z", None);
        joined.is_joined = true;
        let said = [said[0].clone(), joined, said[2].clone()];
        let before = "later".to_owned();
        let by = seen_by(&said, &Until { step: 3, before }).unwrap();
        assert_eq!(
            Timestamp::from_second(by).unwrap().to_string(),
            "2026-12-31T07:20:11Z"
        );
    }
}
