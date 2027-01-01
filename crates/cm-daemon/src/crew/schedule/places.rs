//! Accounts that let only so many conversations of one program run at once, their Antigravity's
//! (`Engine::places`): a task that finds no place waits in the account's own line, and holds up
//! nobody who waits for anything else.

use std::collections::{HashMap, HashSet};

use cm_proto::{CrewGoalWaitReason, CrewTaskState, CrewWait, CrewWaitReason, TeamMemberRef};

use crate::crew::Crew;
use crate::crew::State;
use crate::crew::board::Task;
use crate::crew::engine::Places;
use crate::crew::goals::Goal;

/// How many more tasks each such worker may have at work, and who found no place.
pub(super) struct Lines<'a> {
    left: HashMap<&'a TeamMemberRef, usize>,
    waiting: HashMap<&'a TeamMemberRef, Vec<&'a str>>,
}

impl<'a> Lines<'a> {
    pub(super) fn new(state: &State, places: &'a HashMap<TeamMemberRef, Places>) -> Self {
        let left = places
            .iter()
            .map(|(worker, places)| (worker, left(state, worker, places)));
        Self {
            left: left.collect(),
            waiting: HashMap::new(),
        }
    }

    /// Whether nothing is left for `task`, which then stands in line.
    pub(super) fn is_full_for(&mut self, task: &'a Task) -> bool {
        let is_full = self.left.get(&task.worker) == Some(&0);
        if is_full {
            let line = self.waiting.entry(&task.worker).or_default();
            line.push(&task.id);
        }
        is_full
    }

    pub(super) fn took(&mut self, task: &Task) {
        if let Some(left) = self.left.get_mut(&task.worker) {
            *left = left.saturating_sub(1);
        }
    }

    /// Says of each that found no place where it stands in line.
    pub(super) fn describe(&self, decisions: &mut [(String, Option<CrewWait>)]) {
        let number = |count: usize| u32::try_from(count).unwrap_or(u32::MAX);
        let mut stand: HashMap<&str, (u32, u32)> = HashMap::new();
        for line in self.waiting.values() {
            for (index, id) in line.iter().enumerate() {
                stand.insert(id, (number(index + 1), number(line.len())));
            }
        }
        for (id, wait) in decisions {
            if let (Some(wait), Some((position, queue))) = (wait, stand.get(id.as_str())) {
                wait.position = Some(*position);
                wait.queue = Some(*queue);
            }
        }
    }
}

/// Each task at work has its place, whether its conversation is up yet or not; so has every
/// other conversation of the account's at work, a settled task's that left something running
/// among them. A goal whose 駕駛員 waits for one comes before any task.
fn left(state: &State, worker: &TeamMemberRef, places: &Places) -> usize {
    let working = || {
        let tasks = state.tasks.values();
        tasks.filter(|task| task.state == CrewTaskState::Working && task.worker == *worker)
    };
    let theirs: HashSet<&str> = working()
        .filter_map(|task| task.live.run.as_ref()?.host.as_deref())
        .collect();
    let at_work = places.at_work.iter();
    let others = at_work.filter(|host| !theirs.contains(host.as_str()));
    let goals = state.goals.values().filter(|goal| {
        let awaited = lead_in_line(goal);
        awaited.is_some_and(|lead| lead == worker)
    });
    places
        .limit
        .saturating_sub(working().count() + others.count() + goals.count())
}

/// The lead that `goal` waits for until its account has a place for it.
fn lead_in_line(goal: &Goal) -> Option<&TeamMemberRef> {
    let waiting = goal.waiting.as_ref()?;
    let is_in_line = waiting.reason == CrewGoalWaitReason::Chats;
    Some(&waiting.worker.as_ref().filter(|_| is_in_line)?.worker)
}

impl Crew {
    /// The places of those `workers` whose account lets only so many of them run at once.
    pub(super) fn read_places<'a>(
        &self,
        workers: impl IntoIterator<Item = &'a TeamMemberRef>,
    ) -> HashMap<TeamMemberRef, Places> {
        let Some(engine) = self.engine() else {
            return HashMap::new();
        };
        let limited = workers
            .into_iter()
            .filter_map(|worker| Some((worker.clone(), engine.places(worker)?)));
        limited.collect()
    }

    /// Whether a task that waits in an account's line finds a place now.
    pub(in crate::crew) fn has_place_again(&self) -> bool {
        let waiting: HashSet<TeamMemberRef> = {
            let state = self.state();
            let tasks = state.tasks.values().filter(|task| {
                let wait = task.live.wait.as_ref();
                task.state == CrewTaskState::Waiting
                    && !task.live.is_chat_busy
                    && wait.is_some_and(|wait| wait.reason == CrewWaitReason::Chats)
            });
            tasks.map(|task| task.worker.clone()).collect()
        };
        // Not under the state's lock: counting takes the chat engine's.
        let places = self.read_places(&waiting);
        let state = self.state();
        places
            .iter()
            .any(|(worker, places)| left(&state, worker, places) > 0)
    }

    /// Has the goals whose lead waits for a place look whether there is one now.
    pub(super) fn wake_goals_in_line(&self) {
        let is_any = {
            let state = self.state();
            let mut goals = state.goals.values();
            goals.any(|goal| lead_in_line(goal).is_some())
        };
        if is_any && let Some(lead) = self.lead() {
            lead.look_in_line();
        }
    }
}

#[cfg(test)]
#[path = "places_tests.rs"]
mod tests;
