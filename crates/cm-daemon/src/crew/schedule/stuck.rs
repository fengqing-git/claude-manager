//! Tasks that wait for what will never come by itself: their member is gone, or a task they
//! depend on was discarded. 駕駛員 is told once.

use cm_proto::{CrewClosedHow, CrewTaskState};

use crate::crew::board::Task;
use crate::crew::{Crew, State};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::crew) enum Stuck {
    NoMember,
    /// The discarded ones.
    Discarded(Vec<String>),
}

fn stuck(state: &State, task: &Task) -> Option<Stuck> {
    if task.state != CrewTaskState::Waiting || task.is_read_only {
        return None;
    }
    if state.card(task).is_none() {
        return Some(Stuck::NoMember);
    }
    let discarded: Vec<String> = task
        .depends_on
        .iter()
        .filter(|id| {
            let how = match state.tasks.get(*id) {
                Some(other) => other.closed.as_ref().map(|closed| closed.how),
                None => state.closed.get(*id).copied(),
            };
            how == Some(CrewClosedHow::Discarded)
        })
        .cloned()
        .collect();
    (!discarded.is_empty()).then_some(Stuck::Discarded(discarded))
}

impl Crew {
    /// Tells of the tasks that came to be stuck.
    pub(super) async fn tell_newly_stuck(&self) {
        for (id, why) in self.newly_stuck() {
            self.tell_stuck(&id, why).await;
        }
    }

    fn newly_stuck(&self) -> Vec<(String, Stuck)> {
        let mut state = self.state();
        let now: Vec<(String, Option<Stuck>)> = state
            .tasks
            .values()
            .map(|task| (task.id.clone(), stuck(&state, task)))
            .collect();
        now.into_iter()
            .filter_map(|(id, why)| {
                let task = state.tasks.get_mut(&id)?;
                let was_told = std::mem::replace(&mut task.live.is_told_stuck, why.is_some());
                why.filter(|_| !was_told).map(|why| (id, why))
            })
            .collect()
    }

    /// Whoever asks knows of the tasks that are stuck now: those that wait for `task`, or all.
    pub(in crate::crew) fn knows_stuck(&self, task: Option<&str>) -> Vec<String> {
        let mut state = self.state();
        let found: Vec<String> = state
            .tasks
            .values()
            .filter(|found| stuck(&state, found).is_some())
            .filter(|found| {
                task.is_none_or(|task| found.depends_on.iter().any(|other| other == task))
            })
            .map(|found| found.id.clone())
            .collect();
        for id in &found {
            if let Some(task) = state.tasks.get_mut(id) {
                task.live.is_told_stuck = true;
            }
        }
        found
    }
}
