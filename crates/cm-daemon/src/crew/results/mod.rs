//! What finished tasks came to (`docs/crew.md`〈結果〉): their work is in the work branch, waits
//! to be, or was closed without being merged. The store counts the closed ones; a goal holds
//! the counts, made again whenever a task closes or opens again, and whenever the goal lands.

mod flow;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use cm_proto::{CrewClosedHow, CrewHandInState, CrewTaskResult, CrewTaskState};
use cm_store::CrewClosedTally;
use jiff::Timestamp;

use super::Crew;
use super::board::Task;
use super::handin::is_pending;

/// Done and not in the work branch yet, while the task is open: done, or handed in.
pub(super) fn is_unlanded(task: &Task) -> bool {
    task.state == CrewTaskState::Done || is_pending(task)
}

/// What the task's work came to, once it is done.
pub(super) fn result_of(task: &Task) -> Option<CrewTaskResult> {
    if task.state != CrewTaskState::Closed {
        return is_unlanded(task).then_some(CrewTaskResult::Unlanded);
    }
    let closed = task.closed.as_ref();
    Some(match closed.map(|closed| closed.how) {
        Some(CrewClosedHow::Merged) if closed.is_some_and(|closed| closed.landed_at.is_some()) => {
            CrewTaskResult::Landed
        }
        // Taken in by the project's queue before it was said when.
        Some(CrewClosedHow::Merged)
            if task
                .hand_in
                .as_ref()
                .is_some_and(|hand_in| hand_in.state == CrewHandInState::Merged) =>
        {
            CrewTaskResult::Landed
        }
        Some(CrewClosedHow::Merged) => CrewTaskResult::Unlanded,
        _ => CrewTaskResult::Unmerged,
    })
}

/// How the goal's closed tasks ended, as last counted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Ended {
    /// Merged, and in the work branch.
    pub(super) landed: u32,
    /// Merged into the goal's branch only.
    pub(super) merged: u32,
}

impl Ended {
    /// One more closed task, as it was closed.
    pub(super) fn add(&mut self, task: &Task) {
        match result_of(task) {
            Some(CrewTaskResult::Landed) => self.landed = self.landed.saturating_add(1),
            Some(CrewTaskResult::Unlanded) => self.merged = self.merged.saturating_add(1),
            _ => {}
        }
    }
}

impl Crew {
    /// Marks what landed before it was said when, then counts each goal's closed tasks.
    pub(super) async fn recall_results(&self) -> Result<(), cm_proto::ApiError> {
        let landed: Vec<(String, Timestamp)> = self
            .state()
            .goals
            .values()
            .filter_map(|goal| Some((goal.id.clone(), goal.landing.as_ref()?.at?)))
            .collect();
        let tally = self
            .store
            .call(move |store| {
                store.mark_crew_taken_in()?;
                for (goal, at) in &landed {
                    store.mark_crew_landed(goal, *at, *at)?;
                }
                store.crew_closed_tally(None, &[])
            })
            .await?;
        let mut state = self.state();
        for goal in state.goals.values_mut() {
            goal.ended = Ended::default();
        }
        for (goal, tally) in tally {
            if let Some(found) = state.goals.get_mut(&goal) {
                found.closed = tally.closed;
                found.ended = ended(tally);
            }
        }
        Ok(())
    }

    /// Counts the goal's closed tasks again as the store has them, those open here again left
    /// out, and tells of the goal if that changed its counts.
    pub(super) async fn recount_results(&self, goal: &str) {
        {
            // No task is written meanwhile, so what is read and what is open here agree.
            let _saving = self.saving.lock().await;
            let open_again: Vec<String> = self
                .state()
                .tasks
                .values()
                .filter(|task| task.goal == goal && task.state != CrewTaskState::Closed)
                .map(|task| task.id.clone())
                .collect();
            let wanted = goal.to_owned();
            let tally = self
                .store
                .call(move |store| store.crew_closed_tally(Some(&wanted), &open_again))
                .await;
            let tally = match tally {
                Ok(tally) => tally.into_iter().next().map(|(_, tally)| tally),
                Err(error) => {
                    tracing::warn!(goal, code = %error.code, "could not count a goal's results");
                    return;
                }
            };
            let tally = tally.unwrap_or_default();
            if let Some(found) = self.state().goals.get_mut(goal) {
                found.closed = tally.closed;
                found.ended = ended(tally);
            }
        }
        self.publish_counts(goal);
    }

    /// Recounts in the background: a task of the goal is open again.
    pub(super) fn recount_later(&self, goal: &str) {
        let Some(crew) = self.arc() else { return };
        let (goal, again) = (goal.to_owned(), Arc::clone(&crew));
        crew.spawn(async move { again.recount_results(&goal).await });
    }

    /// What closed merged in the goal up to `until` is in the work branch since `at`: the goal
    /// landed, or its branch has nothing the work branch lacks.
    pub(super) async fn mark_landed(&self, goal: &str, until: Timestamp, at: Timestamp) {
        let marked = {
            let _saving = self.saving.lock().await;
            let held = self.mark_held(goal, until, at);
            let wanted = goal.to_owned();
            let stored = self
                .store
                .call(move |store| store.mark_crew_landed(&wanted, until, at))
                .await;
            let stored = stored.unwrap_or_else(|error| {
                tracing::warn!(goal, code = %error.code, "could not mark what landed");
                0
            });
            if held.is_empty() && stored == 0 {
                return;
            }
            held
        };
        for id in &marked {
            self.publish_task(id);
        }
        self.recount_results(goal).await;
    }

    /// Marks the closed tasks the state still holds; their ids.
    fn mark_held(&self, goal: &str, until: Timestamp, at: Timestamp) -> Vec<String> {
        let mut state = self.state();
        let mut marked = Vec::new();
        for task in state.tasks.values_mut() {
            if task.goal != goal || task.state != CrewTaskState::Closed || task.since > until {
                continue;
            }
            if let Some(closed) = task
                .closed
                .as_mut()
                .filter(|closed| closed.how == CrewClosedHow::Merged && closed.landed_at.is_none())
            {
                closed.landed_at = Some(at);
                marked.push(task.id.clone());
            }
        }
        marked
    }
}

fn ended(tally: CrewClosedTally) -> Ended {
    Ended {
        landed: tally.landed,
        merged: tally.merged,
    }
}
