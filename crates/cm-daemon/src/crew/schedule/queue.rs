//! What a waiting task is told of its queue (`docs/crew.md`): its turn in the scheduler's
//! order, and where it waits for a seat or a capacity, its place, who holds it, and for a seat
//! a rough start.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};

use cm_proto::{CrewTaskState, CrewWait, CrewWaitReason};
use jiff::{SignedDuration, Timestamp};

use super::plan::used;
use crate::crew::State;
use crate::crew::board::Task;

/// Most holders one wait names.
const MAX_HOLDERS: usize = 20;
/// A rough start is said in steps of this many seconds, so that it does not change with every
/// look.
const STEP: i64 = 5 * 60;
/// Fewest finished tasks of a member from which a duration is guessed.
const MIN_SAMPLES: usize = 3;

/// What a task of one member usually takes, from its latest ones in seconds; none from fewer
/// than three.
pub(super) fn typical(mut seconds: Vec<i64>) -> Option<SignedDuration> {
    if seconds.len() < MIN_SAMPLES {
        return None;
    }
    seconds.sort_unstable();
    let middle = seconds.len() / 2;
    let median = if seconds.len() % 2 == 1 {
        seconds[middle]
    } else {
        seconds[middle - 1].midpoint(seconds[middle])
    };
    Some(SignedDuration::from_secs(median.max(1)))
}

/// The scheduler's rank as clients order by it: smallest first, and the same for a task while
/// its rank is.
fn order_of(rank: i64) -> u32 {
    let shifted = rank.saturating_add(i64::from(i32::MAX) + 1);
    u32::try_from(shifted.max(0)).unwrap_or(u32::MAX)
}

/// What several tasks wait for together.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Queue<'a> {
    Seat(&'a str),
    Capacity(&'a str, &'a str),
}

/// Sets `order` on every decided wait, and `position`, `queue`, `holders` and `eta` on those for
/// a seat or a capacity. Called with the decisions of a pass before they are applied.
/// `usual` is what a task of a member takes, by card id.
pub(super) fn describe(
    state: &State,
    decisions: &mut [(String, Option<CrewWait>)],
    usual: &HashMap<String, SignedDuration>,
    now: Timestamp,
) {
    let admitted: HashSet<&str> = decisions
        .iter()
        .filter(|(_, wait)| wait.is_none())
        .map(|(id, _)| id.as_str())
        .collect();
    let mut holding: Vec<&Task> = state
        .tasks
        .values()
        .filter(|task| task.state == CrewTaskState::Working || admitted.contains(task.id.as_str()))
        .collect();
    holding.sort_by_key(|task| task.seq);
    let holders_of = |queue: Queue<'_>| -> Vec<&Task> {
        holding
            .iter()
            .copied()
            .filter(|task| match queue {
                Queue::Seat(member) => task.member.as_deref() == Some(member),
                Queue::Capacity(project, name) => used(state, task).contains(&(project, name)),
            })
            .collect()
    };
    let queued: Vec<Option<Queue<'_>>> = decisions
        .iter()
        .map(|(id, wait)| queue_of(state, state.tasks.get(id)?, wait.as_ref()?, &holders_of))
        .collect();
    let mut lengths: HashMap<Queue<'_>, u32> = HashMap::new();
    for queue in queued.iter().flatten() {
        *lengths.entry(*queue).or_default() += 1;
    }
    let mut places: HashMap<Queue<'_>, u32> = HashMap::new();
    // Per member, when each of its seats is free, soonest first.
    let mut seats: HashMap<&str, BinaryHeap<Reverse<Timestamp>>> = HashMap::new();
    for ((id, wait), queue) in decisions.iter_mut().zip(queued) {
        let (Some(wait), Some(task)) = (wait.as_mut(), state.tasks.get(id.as_str())) else {
            continue;
        };
        wait.order = Some(order_of(task.rank));
        let Some(queue) = queue else { continue };
        let place = places.entry(queue).or_default();
        *place += 1;
        wait.position = Some(*place);
        wait.queue = lengths.get(&queue).copied();
        let holders = holders_of(queue);
        wait.holders = holders
            .iter()
            .take(MAX_HOLDERS)
            .map(|holder| holder.id.clone())
            .collect();
        let Queue::Seat(member) = queue else { continue };
        let (Some(&each), Some(card)) = (usual.get(member), state.card(task)) else {
            continue;
        };
        let free = seats
            .entry(member)
            .or_insert_with(|| free_times(&holders, card.seats, each, now));
        if let Some(Reverse(at)) = free.pop() {
            wait.eta = Some(rounded(at));
            free.push(Reverse(at.saturating_add(each).unwrap_or(at)));
        }
    }
}

/// The queue the wait is in; none when what holds it is not others at work.
fn queue_of<'a>(
    state: &'a State,
    task: &'a Task,
    wait: &CrewWait,
    holders_of: &impl Fn(Queue<'a>) -> Vec<&'a Task>,
) -> Option<Queue<'a>> {
    match wait.reason {
        CrewWaitReason::Seat => {
            let card = state.card(task).filter(|card| !card.is_held)?;
            let queue = Queue::Seat(&card.id);
            let taken = u32::try_from(holders_of(queue).len()).unwrap_or(u32::MAX);
            (taken >= card.seats).then_some(queue)
        }
        CrewWaitReason::Capacity => {
            let full = wait.capacity.as_deref()?;
            let (project, name) = used(state, task)
                .into_iter()
                .find(|(_, name)| *name == full)?;
            Some(Queue::Capacity(project, name))
        }
        _ => None,
    }
}

/// When each of a member's `seats` is free: those held now once their tasks have taken what one
/// usually does.
fn free_times(
    holders: &[&Task],
    seats: u32,
    typical: SignedDuration,
    now: Timestamp,
) -> BinaryHeap<Reverse<Timestamp>> {
    let mut ends: Vec<Timestamp> = holders
        .iter()
        .map(|task| {
            let started = task.started_at.unwrap_or(now);
            started.saturating_add(typical).unwrap_or(now).max(now)
        })
        .collect();
    ends.sort_unstable();
    let seats = usize::try_from(seats).unwrap_or(usize::MAX);
    // With more at work than there are seats, the first to end free none.
    let over = ends.len().saturating_sub(seats);
    let idle = seats.saturating_sub(ends.len()).min(MAX_HOLDERS);
    ends.into_iter()
        .skip(over)
        .chain(std::iter::repeat_n(now, idle))
        .map(Reverse)
        .collect()
}

fn rounded(at: Timestamp) -> Timestamp {
    let steps = at.as_second().div_euclid(STEP) + i64::from(at.as_second().rem_euclid(STEP) > 0);
    Timestamp::from_second(steps * STEP).unwrap_or(at)
}

#[cfg(test)]
#[path = "queue_tests.rs"]
mod tests;
