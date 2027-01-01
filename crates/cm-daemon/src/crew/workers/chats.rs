//! Tasks that found every conversation the crew may keep in use (`docs/crew.md`〈執行〉): they
//! start as others end, and 駕駛員 hears once when that takes long. Nothing of the person's is
//! closed for them.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

use cm_proto::{CrewTaskState, CrewWaitReason};
use tokio::time::Instant;

use crate::crew::news::News;
use crate::crew::{Crew, State};

/// How long tasks wait for a conversation before 駕駛員 hears of it.
const TELL_AFTER: Duration = Duration::from_mins(5);

#[derive(Default)]
pub(super) struct Waiting {
    /// Since when each task that has not started since found no room.
    since: HashMap<String, Instant>,
    /// Goals whose 駕駛員 heard of the wait there is now.
    told: HashSet<String>,
}

/// What a look at the waiting tasks calls for.
#[derive(Default)]
struct Look {
    /// Tasks there is room to try again.
    again: Vec<String>,
    /// By goal, the tasks of one that waited long.
    tell: BTreeMap<String, Vec<String>>,
}

impl State {
    /// The task's place in the line for a conversation, first being 1, and how many wait.
    pub(in crate::crew) fn chat_place(&self, task: &str) -> Option<(u32, u32)> {
        let since = &self.capacity.chats.since;
        let mut line: Vec<(Instant, i64, &str)> = self
            .tasks
            .values()
            .filter(|task| task.live.is_chat_busy)
            .filter_map(|task| Some((*since.get(&task.id)?, task.seq, task.id.as_str())))
            .collect();
        line.sort_unstable();
        let index = line.iter().position(|(.., id)| *id == task)?;
        let count = |number: usize| u32::try_from(number).unwrap_or(u32::MAX);
        Some((count(index + 1), count(line.len())))
    }

    /// Looks at who waits for a conversation, `room` of which are free.
    fn look_at_chat_waits(&mut self, room: usize, now: Instant) -> Look {
        let Self {
            tasks, capacity, ..
        } = self;
        let waiting = &mut capacity.chats;
        for task in tasks.values_mut().filter(|task| task.live.is_chat_busy) {
            if task.state == CrewTaskState::Waiting {
                waiting.since.entry(task.id.clone()).or_insert(now);
            } else {
                task.live.is_chat_busy = false;
            }
        }
        waiting.since.retain(|id, _| {
            tasks.get(id).is_some_and(|task| match task.state {
                CrewTaskState::Waiting => {
                    let wait = task.live.wait.as_ref();
                    task.live.is_chat_busy
                        || wait.is_none_or(|wait| wait.reason == CrewWaitReason::Chats)
                }
                // Being tried again: not over until its program is up.
                CrewTaskState::Working => !task.live.run.as_ref().is_some_and(|run| run.is_started),
                _ => false,
            })
        });
        let mut busy: Vec<_> = tasks
            .values_mut()
            .filter(|task| task.live.is_chat_busy)
            .filter_map(|task| Some((*waiting.since.get(&task.id)?, task.seq, task)))
            .collect();
        busy.sort_by_key(|(since, seq, _)| (*since, *seq));
        let still = busy.split_off(room.min(busy.len()));
        let mut look = Look::default();
        for (_, _, task) in busy {
            task.live.is_chat_busy = false;
            look.again.push(task.id.clone());
        }
        let long: HashSet<String> = still
            .iter()
            .filter(|(since, ..)| now.duration_since(*since) >= TELL_AFTER)
            .map(|(_, _, task)| task.goal.clone())
            .filter(|goal| !waiting.told.contains(goal))
            .collect();
        for (_, _, task) in still {
            if long.contains(&task.goal) {
                let told = look.tell.entry(task.goal.clone()).or_default();
                told.push(task.id.clone());
            }
        }
        waiting.told.extend(long);
        let waited: HashSet<&str> = waiting
            .since
            .keys()
            .filter_map(|id| Some(tasks.get(id)?.goal.as_str()))
            .collect();
        waiting.told.retain(|goal| waited.contains(goal.as_str()));
        look
    }
}

impl Crew {
    /// Tries those there is room for again, and tells 駕駛員 of a long wait once.
    pub(in crate::crew) async fn check_chats(&self) {
        // Not under the state's lock: counting takes the chat engine's.
        let room = self.engine().map_or(0, |engine| engine.chat_room());
        let look = self.state().look_at_chat_waits(room, Instant::now());
        for id in &look.again {
            self.publish_task(id);
        }
        if !look.again.is_empty() || self.has_place_again() {
            self.kick();
        }
        for (goal, tasks) in look.tell {
            self.tell(&goal, News::ChatsBusy { tasks }, true).await;
        }
    }
}
