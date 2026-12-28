//! Where a decision on a command ends in its member's conversation. One row of it may hold several
//! messages, and nothing in the words says where a command or a note stops: only the record of
//! decisions does, from which each is worded again as the member was told it.

use std::cmp::Reverse;
use std::sync::OnceLock;

use cm_proto::CrewSpeaker;
use cm_store::CrewAskRecord;
use jiff::{SignedDuration, Timestamp};
use serde::Deserialize;

use super::kept_back::without_commands;
use super::notice::{Held, decided, deciders, heading_of};
use crate::crew::Crew;
use crate::crew::board::record::from_json;
use crate::crew::engine::inert;

/// An account's Linux, which says when a row came, may be behind this computer by as much.
const CLOCKS_APART: SignedDuration = SignedDuration::from_hours(1);
/// What parts one message from the next in a row.
const JOINT: &str = "\n\n";
/// The mark Claude Code closes a paste with, and what stands in it.
const PASTE_ENDS: &str = "\n</pasted_content id=\"";

/// The commands decided in one member's conversation; none is known by default.
#[derive(Debug, Clone, Default)]
pub(crate) struct DecidedCommands(Vec<Decided>);

/// One, as the record of decisions keeps it.
#[derive(Debug, Clone)]
struct Decided {
    command: String,
    note: Option<String>,
    by: CrewSpeaker,
    is_approved: bool,
    asked_at: Timestamp,
    /// [`Self::wordings`], put together once: a page may hold many decisions, and a note be long.
    worded: OnceLock<Vec<String>>,
}

/// What of a record's body tells the member something (`crew::asks::approve`).
#[derive(Deserialize)]
struct Body {
    command: String,
    #[serde(default)]
    note: Option<String>,
}

impl DecidedCommands {
    pub(crate) fn of(records: Vec<CrewAskRecord>) -> Self {
        Self(records.into_iter().filter_map(Decided::of).collect())
    }

    /// What a phone is shown of `text`, which came at `at`, when it holds a command: who decided
    /// what, without the command and the note, and whatever comes after where that is known to
    /// begin. Where it is not, nothing after the first sentence.
    pub(crate) fn taken_out_of(&self, text: &str, at: Timestamp) -> Option<String> {
        let latest = at.saturating_add(CLOCKS_APART).unwrap_or(Timestamp::MAX);
        without_commands(text, |told| {
            // The farthest end holds every other decision that would fit; where several end there,
            // the first that was asked for counts.
            let ends = self
                .0
                .iter()
                .filter_map(|decided| Some((decided.end_in(told)?, Reverse(decided.asked_at))));
            let (end, Reverse(asked_at)) = ends.max()?;
            // One asked for since is none of the row's: its own is not known then, and a nearer end
            // may lie within that command.
            (asked_at <= latest).then_some(end)
        })
    }
}

impl Decided {
    fn of(record: CrewAskRecord) -> Option<Self> {
        let Body { command, note } = from_json(&record.body)?;
        let by = match record.answered_by.as_deref()? {
            "user" => CrewSpeaker::You,
            "lead" => CrewSpeaker::Lead,
            _ => return None,
        };
        Some(Self {
            command,
            note,
            by,
            is_approved: record.answer.as_deref()? == "approved",
            asked_at: record.created_at,
            worded: OnceLock::new(),
        })
    }

    /// Where it ends in `told`, when that begins with the whole of it, word for word.
    fn end_in(&self, told: &str) -> Option<usize> {
        let after = deciders(self.by)
            .iter()
            .find_map(|who| told.strip_prefix(&heading_of(who, self.is_approved)))?;
        let worded = self.worded.get_or_init(|| self.wordings()).iter();
        let end = worded
            .filter(|words| after.strip_prefix(words.as_str()).is_some_and(is_over))
            .map(String::len)
            .max()?;
        Some(told.len() - after.len() + end)
    }

    /// All of it but its first sentence, in each way its member may hold that.
    fn wordings(&self) -> Vec<String> {
        // The first sentence alone says who, by whichever name.
        let who = deciders(self.by)[0];
        let heading = heading_of(who, self.is_approved);
        let held: &[Held] = if self.is_approved {
            &Held::ALL
        } else {
            &[Held::Once]
        };
        let mut wordings: Vec<String> = held
            .iter()
            .map(|held| {
                decided(
                    &self.command,
                    who,
                    self.is_approved,
                    *held,
                    self.note.as_deref(),
                )
            })
            // As Claude Code's box takes it, and as Codex does.
            .flat_map(|words| [inert(&words), words])
            .filter_map(|words| Some(words.strip_prefix(&heading)?.to_owned()))
            .collect();
        wordings.dedup();
        wordings
    }
}

/// Whether a message may end before `rest`.
fn is_over(rest: &str) -> bool {
    let closes_paste = |rest: &str| {
        rest.strip_prefix(PASTE_ENDS)
            .is_some_and(|rest| !rest.trim_end().contains('\n'))
    };
    rest.trim().is_empty() || rest.starts_with(JOINT) || closes_paste(rest)
}

impl Crew {
    /// The commands decided in conversation `session`; none where it is no member's, or where
    /// they cannot be read.
    pub(crate) async fn decided_in(&self, session: &str) -> DecidedCommands {
        let session = session.to_owned();
        let read = self
            .store
            .call(move |store| store.crew_commands_decided_in(&session))
            .await;
        match read {
            Ok(records) => DecidedCommands::of(records),
            Err(error) => {
                tracing::warn!(code = %error.code, "could not read which commands were decided");
                DecidedCommands::default()
            }
        }
    }
}
