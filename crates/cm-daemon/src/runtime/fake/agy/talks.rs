//! The conversations that a simulated account's agy has, as a test puts them there: those that
//! somebody began in a terminal, too.

use std::collections::BTreeMap;
use std::time::Duration;

use cm_instance::{
    AgyCleaned, AgyError, AgyForkUntil, AgyForked, AgyFound, AgyListed, AgyListing, AgyOpen,
    AgyPastKnown, AgyPastRead, AgyStep, AgyTold, InstanceError,
};
use cm_proto::ApiError;
use jiff::Timestamp;
use serde_json::Value;

use super::super::FakeAccount;
use super::{AgyPerson, Held};

#[derive(Debug, Default)]
pub(super) struct Talks {
    all: BTreeMap<String, (AgyTalk, u64)>,
    /// Goes up with each that a test puts there.
    count: u64,
    /// What agy itself was started for.
    asked: Vec<String>,
    /// Deleting one fails half-way.
    is_stuck: bool,
    /// So does reading what was said in one.
    is_mute: bool,
    copies_take: Duration,
    reads_take: Duration,
    /// Its files cannot be read, so nobody can say which there are.
    is_out_of_reach: bool,
}

/// One conversation.
#[derive(Debug, Clone, Default)]
pub struct AgyTalk {
    pub id: String,
    pub cwd: String,
    pub title: Option<String>,
    /// What was said first.
    pub words: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    /// Nobody ever spoke in it, or it is a subagent's.
    pub is_unlisted: bool,
    /// The `params` of all that `session/load` tells.
    pub told: Vec<Value>,
    /// The number of each step, when it was and whether the person said it.
    pub steps: Vec<(u64, Timestamp, bool)>,
    pub is_in_terminal: bool,
    pub is_elsewhere: bool,
    /// More of it than is read at once.
    pub is_too_long: bool,
}

impl Talks {
    fn within_reach(&self) -> Result<(), InstanceError> {
        if self.is_out_of_reach {
            return Err(failed("look: unreadable: Permission denied"));
        }
        Ok(())
    }
}

impl AgyTalk {
    fn open(&self) -> AgyOpen {
        AgyOpen {
            in_terminal: self.is_in_terminal,
            elsewhere: self.is_elsewhere,
        }
    }

    /// Without what was said after `step`: a message has no name in what is told, and stands
    /// before the first of its answer.
    fn upto(mut self, step: Option<u64>) -> Self {
        let Some(step) = step else {
            return self;
        };
        let number = |params: &Value| {
            let name = params["update"]["messageId"].as_str()?;
            name.strip_prefix("step-")?.parse::<u64>().ok()
        };
        let last = self
            .told
            .iter()
            .rposition(|params| number(params) == Some(step));
        self.told.truncate(last.map_or(0, |last| last + 1));
        self.steps.retain(|(number, ..)| *number <= step);
        self
    }

    fn listed(&self, version: u64) -> AgyListed {
        AgyListed {
            conversation: self.id.clone(),
            cwd: self.cwd.clone(),
            title: self.title.clone(),
            updated_at: Some(self.updated_at.to_string()),
            created_at: Some(self.created_at.to_string()),
            words: self.words.clone(),
            stamp: version.to_string(),
        }
    }
}

impl FakeAccount {
    pub(crate) async fn agy_conversations(
        &self,
        mark: Option<&str>,
    ) -> Result<AgyListing, ApiError> {
        self.in_agy(|held| {
            held.talks.within_reach()?;
            let all = held.talks.all.iter();
            let now: Vec<String> = all
                .map(|(id, (_, version))| format!("{id} {version}"))
                .collect();
            let now = now.join("\n");
            if mark == Some(&now) {
                let mark = now;
                return Ok(AgyListing { mark, found: None });
            }
            if !held.talks.all.is_empty() {
                held.asked("list")?;
            }
            let there = held.talks.all.keys().cloned().collect();
            let talks = held.talks.all.values();
            let listed = talks.filter(|(talk, _)| !talk.is_unlisted);
            let listed = listed
                .map(|(talk, version)| talk.listed(*version))
                .collect();
            Ok(AgyListing {
                mark: now,
                found: Some(AgyFound { listed, there }),
            })
        })
        .await
    }

    pub(crate) async fn agy_past(
        &self,
        conversation: &str,
        known: AgyPastKnown<'_>,
    ) -> Result<AgyPastRead, ApiError> {
        let take = self.with_agy(|held| held.talks.reads_take);
        tokio::time::sleep(take).await;
        self.in_agy(|held| {
            held.talks.within_reach()?;
            let Some((talk, version)) = held.talks.all.get(conversation).cloned() else {
                return Ok(AgyPastRead::Missing);
            };
            let now = version.to_string();
            if known.stamp == Some(&now) {
                return Ok(AgyPastRead::Same);
            }
            if talk.is_too_long && known.too_long == Some(&now) {
                return Ok(AgyPastRead::TooLong { stamp: now });
            }
            held.asked(&format!("past {conversation}"))?;
            if talk.is_too_long {
                return Ok(AgyPastRead::TooLong { stamp: now });
            }
            if held.talks.is_mute {
                return Err(failed("past: ended: it took too long"));
            }
            let step = |(number, at, is_persons): (u64, Timestamp, bool)| AgyStep {
                number,
                at: at.to_string(),
                is_persons,
            };
            Ok(AgyPastRead::Told {
                told: AgyTold::of(talk.told),
                steps: talk.steps.into_iter().map(step).collect(),
                stamp: now,
            })
        })
        .await
    }

    pub(crate) async fn fork_agy_conversation(
        &self,
        conversation: &str,
        cwd: &str,
        until: Option<AgyForkUntil>,
    ) -> Result<AgyForked, ApiError> {
        let take = self.with_agy(|held| held.talks.copies_take);
        tokio::time::sleep(take).await;
        self.in_agy(|held| {
            held.talks.within_reach()?;
            let Some((talk, _)) = held.talks.all.get(conversation).cloned() else {
                return Ok(AgyForked::Missing);
            };
            if talk.is_in_terminal {
                return Ok(AgyForked::InTerminal);
            }
            let step = until.map(|until| until.step);
            let by = until.and_then(|until| until.by);
            let mut steps = talk.steps.iter();
            let at = steps.find_map(|(number, at, _)| (Some(*number) == step).then_some(*at));
            if at.zip(by).is_some_and(|(at, by)| at.as_second() > by) {
                return Ok(AgyForked::Changed);
            }
            let upto = step.map_or_else(|| "all".to_owned(), |step| step.to_string());
            held.asked(&format!("fork {conversation} {upto}"))?;
            let id = uuid::Uuid::new_v4().hyphenated().to_string();
            held.talks.count += 1;
            let made = AgyTalk {
                id: id.clone(),
                cwd: cwd.to_owned(),
                is_elsewhere: false,
                ..talk.upto(step)
            };
            held.talks.all.insert(id.clone(), (made, held.talks.count));
            Ok(AgyForked::Made(id))
        })
        .await
    }

    pub(crate) async fn agy_open(&self, conversation: &str) -> Result<AgyOpen, ApiError> {
        self.in_agy(|held| {
            let talk = held.talks.all.get(conversation);
            Ok(talk.map(|(talk, _)| talk.open()).unwrap_or_default())
        })
        .await
    }

    pub(crate) async fn delete_agy_conversation(
        &self,
        conversation: &str,
    ) -> Result<AgyCleaned, ApiError> {
        self.in_agy(|held| {
            held.talks.within_reach()?;
            let open = held
                .talks
                .all
                .get(conversation)
                .map(|(talk, _)| talk.open());
            if let Some(open) = open.filter(|open| *open != AgyOpen::default()) {
                return Ok(AgyCleaned::Open(open));
            }
            held.talks.asked.push(format!("clean {conversation}"));
            if held.talks.is_stuck {
                return Err(failed("clean: ended: it took too long"));
            }
            let was_there = held.talks.all.remove(conversation).is_some();
            Ok(AgyCleaned::Gone { was_there })
        })
        .await
    }
}

/// What a test brings about, or wants to know.
impl FakeAccount {
    /// It is there from now on, or somebody said something in it.
    pub(crate) fn put_agy_talk(&self, talk: AgyTalk) {
        self.with_agy(|held| {
            held.talks.count += 1;
            let version = held.talks.count;
            held.talks.all.insert(talk.id.clone(), (talk, version));
        });
    }

    /// Nobody says anything in it, but somebody has it open, or has no more.
    pub(crate) fn open_agy_talk(&self, id: &str, open: AgyOpen) {
        self.with_agy(|held| {
            if let Some((talk, _)) = held.talks.all.get_mut(id) {
                (talk.is_in_terminal, talk.is_elsewhere) = (open.in_terminal, open.elsewhere);
            }
        });
    }

    /// Somebody deleted it in a terminal.
    pub(crate) fn drop_agy_talk(&self, id: &str) {
        self.with_agy(|held| held.talks.all.remove(id));
    }

    /// Whether it tells nothing of what was said from now on.
    pub(crate) fn hold_agy_reading(&self, is_mute: bool) {
        self.with_agy(|held| held.talks.is_mute = is_mute);
    }

    /// Whether its files can be read no more from now on, though they are there.
    pub(crate) fn hold_agy_files(&self, is_out_of_reach: bool) {
        self.with_agy(|held| held.talks.is_out_of_reach = is_out_of_reach);
    }

    /// How long making a copy of one takes from now on.
    pub(crate) fn slow_agy_copies(&self, take: Duration) {
        self.with_agy(|held| held.talks.copies_take = take);
    }

    /// How long telling of what was said in one takes from now on.
    pub(crate) fn slow_agy_reading(&self, take: Duration) {
        self.with_agy(|held| held.talks.reads_take = take);
    }

    /// Whether deleting one fails half-way from now on.
    pub(crate) fn hold_agy_cleaning(&self, is_stuck: bool) {
        self.with_agy(|held| held.talks.is_stuck = is_stuck);
    }

    pub(crate) fn agy_talks(&self) -> Vec<String> {
        self.with_agy(|held| held.talks.all.keys().cloned().collect())
    }

    /// What agy was started for since this was last called.
    pub(crate) fn take_agy_talks_asked(&self) -> Vec<String> {
        self.with_agy(|held| std::mem::take(&mut held.talks.asked))
    }
}

impl Held {
    /// agy starts for this: signed out it says no.
    fn asked(&mut self, what: &str) -> Result<(), InstanceError> {
        self.talks.asked.push(what.to_owned());
        let is_somebody = matches!(self.person, AgyPerson::Account(_)) && !self.wants_key;
        if is_somebody || self.key.is_some() {
            return Ok(());
        }
        Err(failed("refused: session/list: -32000"))
    }
}

fn failed(detail: &str) -> InstanceError {
    AgyError::Conversations(detail.to_owned()).into()
}
