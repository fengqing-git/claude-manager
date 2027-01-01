//! A conversation that goes on in a copy for another account (`docs/cross-account.md`). Claude
//! Code asks what to do with one that another account started, and where the person chooses
//! `Copy to … and continue` it goes on in a copy with an id of its own, which it tells nobody
//! before its first turn. So Linux is asked (`find.py`): the Claude Code of the conversation has
//! registered the session it is in, and that is the copy where its first message comes from the
//! conversation and it belongs to another account than that. A branch or a fork is made under the
//! account the conversation belongs to, and is never taken for one.
//!
//! To the person the copy is the conversation: all that is kept of the original goes along, at
//! once (`carry_over`, `Store::copy_conversation`). What is on its way is in the host's
//! `conversation.json` before that, so that a daemon that ended meanwhile goes on with it.

mod carry;

use std::time::Duration;

use cm_conversations::{MAX_TITLE, one_line};
use cm_model::InstanceId;
use serde::{Deserialize, Serialize};

pub(crate) use self::carry::{Listed, carry_over, finish};
use super::runners::{LaunchStart, RunnerConfig};
use super::service::ChatService;
use crate::conversations::known_as;
use crate::runtime::Account;

const FIND: &str = include_str!("find.py");
/// A busy computer takes its time. What asked may go on meanwhile and hear of it late.
const FIND_TIME: Duration = Duration::from_secs(60);
const MAX_ANSWER: usize = 1024 * 1024;

/// A copy Claude Code made for another account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AccountCopy {
    /// The conversation it goes on from.
    pub(crate) from: String,
    pub(crate) session: String,
    /// What Claude Code called it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) made_title: Option<String>,
}

impl AccountCopy {
    /// Whether what was read back from a file is one that could have been kept.
    pub(crate) fn is_sound(&self) -> bool {
        cm_proto::chat::is_session_id(&self.from)
            && cm_proto::chat::is_session_id(&self.session)
            && self.from != self.session
    }
}

/// A copy that is taken up again goes by the id it had before, as it does in the tab it was made
/// in: Claude knows it as a sub-session by that one.
pub(crate) async fn keep_its_id(
    service: &ChatService,
    instance: InstanceId,
    config: &mut RunnerConfig,
) {
    let LaunchStart::Resume { session } = &config.start else {
        return;
    };
    if let Some(store) = service.surroundings.archive.links()
        && config.chain.is_empty()
    {
        config
            .chain
            .extend(known_as(&store, instance, session).await);
    }
}

/// Which session may be the copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Candidate {
    /// The one that Claude Code named.
    Session(String),
    /// The one that the Claude Code started with this rendezvous is in.
    OfLaunch(String),
}

/// The copy of `original` for another account, where `candidate` is one; none where it is not, or
/// where Linux could not tell.
pub(crate) async fn find(
    linux: &Account,
    original: &str,
    candidate: &Candidate,
) -> Option<AccountCopy> {
    let answer = linux
        .service_output(argv(original, candidate), MAX_ANSWER, FIND_TIME)
        .await
        .inspect_err(|error| {
            tracing::warn!(%error, "could not ask Linux whether a conversation goes on in a copy");
        })
        .ok()?;
    parse(original, &answer)
}

fn argv(original: &str, candidate: &Candidate) -> Vec<String> {
    let (session, rendezvous) = match candidate {
        Candidate::Session(session) => (session.as_str(), ""),
        Candidate::OfLaunch(rendezvous) => ("", rendezvous.as_str()),
    };
    ["python3", "-I", "-c", FIND, original, session, rendezvous]
        .into_iter()
        .map(str::to_owned)
        .collect()
}

fn parse(original: &str, answer: &[u8]) -> Option<AccountCopy> {
    #[derive(Deserialize)]
    struct Answer {
        session: Option<String>,
        title: Option<String>,
    }
    let Answer { session, title } = serde_json::from_slice(answer).ok()?;
    let title = title.map(|title| one_line(&title, MAX_TITLE));
    let copy = AccountCopy {
        from: original.to_owned(),
        session: session?,
        made_title: title.filter(|title| !title.is_empty()),
    };
    copy.is_sound().then_some(copy)
}

// It is a program of Linux's.
#[cfg(test)]
#[cfg(unix)]
mod find_tests;
#[cfg(test)]
mod tests;
