//! A hand-in 監工 asks for where the project asks before landing: as a goal's landing does, it
//! waits for the person, who hands the task in themselves (`docs/crew.md`〈交件〉). Their own
//! merge, in the app or on a phone, hands in at once, as their own landing lands at once.

use cm_proto::{ApiError, CrewTaskState};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::crew::actions::By;
use crate::crew::board::Task;
use crate::crew::board::record::{from_json, json};
use crate::crew::{Crew, State};

/// What 監工 is told when its merge waits for the person.
pub(in crate::crew) const ASKS_FIRST: &str = "the project asks before handing in: it waits for \
    the person, who sees the hand-in command and hands it in from the app. Do not merge it \
    again; tell the person it is ready";

/// 監工's merge of a task that the person has yet to say yes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::crew) struct HandInAsk {
    pub(in crate::crew) at: Timestamp,
    /// When the task had settled then, to the millisecond the store keeps: once it settles
    /// again the ask is over.
    settled_ms: Option<i64>,
}

/// The mark of a task's ask; the last colon keeps one id from matching another.
fn mark(task: &str) -> String {
    format!("hand_in_ask:{task}:")
}

fn settled_ms(task: &Task) -> Option<i64> {
    task.settled_at.map(Timestamp::as_millisecond)
}

impl HandInAsk {
    /// Whether it still waits for the person: the task settled as it was then, and nobody
    /// handed it in since.
    pub(in crate::crew) fn stands(&self, task: &Task) -> bool {
        matches!(task.state, CrewTaskState::Done | CrewTaskState::Stopped)
            && self.settled_ms == settled_ms(task)
            && task
                .hand_in
                .as_ref()
                .is_none_or(|hand_in| hand_in.at < self.at)
    }
}

impl State {
    /// The hand-in command that waits for the person's yes on the task, and since when.
    pub(in crate::crew) fn hand_in_asked(&self, task: &Task) -> Option<(String, Timestamp)> {
        let ask = task.live.hand_in_ask.filter(|ask| ask.stands(task))?;
        let project = &self.project(&task.project)?.view;
        let hand_in = project
            .hand_in
            .as_ref()
            .filter(|_| project.ask_before_landing)?;
        Some((hand_in.command.clone(), ask.at))
    }
}

impl Crew {
    /// Whether the merge waits for the person instead of handing the task in: 監工's, of a task
    /// it could merge, in a project that hands work in and asks before landing.
    pub(in crate::crew) fn asks_before_hand_in(&self, id: &str, by: By) -> bool {
        if by != By::Lead {
            return false;
        }
        let state = self.state();
        let Some(task) = state.tasks.get(id) else {
            return false;
        };
        // Any other is refused as a merge of it would be.
        let may_merge = match task.state {
            CrewTaskState::Done => task.live.unread.is_empty(),
            CrewTaskState::Stopped => true,
            _ => false,
        };
        may_merge
            && !task.is_read_only
            && state.project(&task.project).is_some_and(|project| {
                project.view.ask_before_landing && project.view.hand_in.is_some()
            })
    }

    /// Leaves the task's hand-in for the person; the first ask's time stays.
    pub(in crate::crew) async fn ask_hand_in(&self, id: &str) {
        let now = Timestamp::now();
        let asked = self.edit(id, |task| {
            let standing = task.live.hand_in_ask.filter(|ask| ask.stands(task));
            let ask = standing.unwrap_or(HandInAsk {
                at: now,
                settled_ms: settled_ms(task),
            });
            task.live.hand_in_ask = Some(ask);
            standing.is_none().then_some(ask)
        });
        let Some(Some(ask)) = asked else { return };
        let (key, value) = (mark(id), json(&ask));
        let kept = self
            .store
            .call(move |store| store.set_crew_mark(&key, &value))
            .await;
        if let Err(error) = kept {
            tracing::warn!(task = id, code = %error.code, "could not keep a hand-in ask");
        }
        self.publish_task(id);
    }

    /// Forgets an ask that is over: the task went on, was handed in or closed.
    pub(in crate::crew) async fn forget_old_hand_in_ask(&self, id: &str) {
        let is_over = self.edit(id, |task| {
            let is_over = task.live.hand_in_ask.is_some_and(|ask| !ask.stands(task));
            if is_over {
                task.live.hand_in_ask = None;
            }
            is_over
        });
        if is_over != Some(true) {
            return;
        }
        let key = mark(id);
        let forgotten = self
            .store
            .call(move |store| store.forget_crew_marks(&key))
            .await;
        if let Err(error) = forgotten {
            tracing::warn!(task = id, code = %error.code, "could not forget a hand-in ask");
        }
    }

    /// Puts back the asks an earlier daemon kept that still wait for the person.
    pub(in crate::crew) async fn recall_hand_in_asks(&self) -> Result<(), ApiError> {
        let ids: Vec<String> = {
            let state = self.state();
            let settled = state
                .tasks
                .values()
                .filter(|task| matches!(task.state, CrewTaskState::Done | CrewTaskState::Stopped));
            settled.map(|task| task.id.clone()).collect()
        };
        let found = self
            .store
            .call(move |store| {
                ids.into_iter()
                    .map(|id| Ok((store.crew_mark(&mark(&id))?, id)))
                    .collect::<Result<Vec<_>, cm_store::StoreError>>()
            })
            .await?;
        for (kept, id) in found {
            let Some(ask) = kept.as_deref().and_then(from_json::<HandInAsk>) else {
                continue;
            };
            self.edit(&id, |task| {
                if ask.stands(task) {
                    task.live.hand_in_ask = Some(ask);
                }
            });
        }
        Ok(())
    }
}

#[cfg(test)]
#[cfg(unix)]
#[path = "ask_tests.rs"]
mod tests;
