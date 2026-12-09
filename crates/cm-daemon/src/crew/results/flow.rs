//! `crew.flow`: how a goal's work flows into the work branch (`docs/crew.md`〈流動〉): what got
//! there today and yesterday, what is done and waits to, how the work branch stands as the
//! project's merge queue says, and where tasks wait, the most stuck first.

use cm_proto::{
    ApiError, CrewBranchHealth, CrewBranchState, CrewFlow, CrewFlowStage, CrewFlowStep, CrewNext,
    CrewTaskState, CrewWaitReason,
};
use cm_store::CrewFlowRecord;
use jiff::{Timestamp, Zoned};

use super::is_unlanded;
use crate::crew::Crew;
use crate::crew::board::Task;
use crate::crew::board::record::{from_json, json};
use crate::crew::goals::goal_not_found;
use crate::crew::handin::is_pending;

/// The crew mark that keeps what a project's merge queue last said of its work branch.
fn branch_mark(project: &str) -> String {
    format!("branch:{project}")
}

/// What waits at one stage: how many, since when in all (milliseconds), the longest.
#[derive(Debug, Clone, Copy, Default)]
struct Waits {
    count: u32,
    sum: i128,
    oldest: Option<Timestamp>,
}

impl Waits {
    fn add(&mut self, since: Timestamp) {
        self.add_many(1, i128::from(since.as_millisecond()), Some(since));
    }

    fn add_many(&mut self, count: u32, sum: i128, oldest: Option<Timestamp>) {
        if count == 0 {
            return;
        }
        self.count = self.count.saturating_add(count);
        self.sum += sum;
        self.oldest = match (self.oldest, oldest) {
            (Some(one), Some(other)) => Some(one.min(other)),
            (one, other) => one.or(other),
        };
    }

    /// How long its tasks wait in all at `now`.
    fn total(&self, now: Timestamp) -> i128 {
        i128::from(self.count) * i128::from(now.as_millisecond()) - self.sum
    }

    /// The mean of when they began to wait.
    fn mean(&self) -> Option<Timestamp> {
        let count = i128::from(self.count);
        let mean = i64::try_from(self.sum.checked_div(count)?).ok()?;
        Timestamp::from_millisecond(mean).ok()
    }
}

/// The stages, in the order of the way into the work branch.
const STEPS: [CrewFlowStep; 5] = [
    CrewFlowStep::Start,
    CrewFlowStep::Lead,
    CrewFlowStep::You,
    CrewFlowStep::Queue,
    CrewFlowStep::Land,
];

fn slot(step: CrewFlowStep) -> usize {
    match step {
        CrewFlowStep::Start => 0,
        CrewFlowStep::Lead => 1,
        CrewFlowStep::You => 2,
        CrewFlowStep::Queue => 3,
        CrewFlowStep::Land => 4,
    }
}

/// Where an open task waits on its way into the work branch, and since when.
fn stage_of(task: &Task, next: CrewNext) -> Option<(CrewFlowStep, Timestamp)> {
    if task.state == CrewTaskState::Closed {
        return None;
    }
    if next == CrewNext::You {
        let asked = task.question.as_ref().map(|question| question.at);
        return Some((CrewFlowStep::You, asked.unwrap_or(task.since)));
    }
    if is_pending(task) {
        let handed = task.hand_in.as_ref().map(|hand_in| hand_in.at);
        return Some((CrewFlowStep::Queue, handed.unwrap_or(task.since)));
    }
    if next == CrewNext::Lead {
        return Some((CrewFlowStep::Lead, task.since));
    }
    // What it waits for is short: not what it depends on, a condition, or a pause.
    let is_short = task.live.wait.as_ref().is_some_and(|wait| {
        matches!(
            wait.reason,
            CrewWaitReason::Seat
                | CrewWaitReason::Resting
                | CrewWaitReason::Memory
                | CrewWaitReason::Capacity
                | CrewWaitReason::Quota
                | CrewWaitReason::Chats
        )
    });
    (task.state == CrewTaskState::Waiting && is_short).then_some((CrewFlowStep::Start, task.since))
}

/// The stages where something waits, the most stuck first: by how long all of it waits.
fn ranked(stages: [(CrewFlowStep, Waits); 5], now: Timestamp) -> Vec<CrewFlowStage> {
    let mut waiting: Vec<(CrewFlowStep, Waits)> = stages
        .into_iter()
        .filter(|(_, waits)| waits.count > 0)
        .collect();
    waiting.sort_by(|(_, one), (_, other)| {
        other
            .total(now)
            .cmp(&one.total(now))
            .then(other.count.cmp(&one.count))
    });
    waiting
        .into_iter()
        .filter_map(|(step, waits)| {
            Some(CrewFlowStage {
                step,
                count: waits.count,
                oldest: waits.oldest?,
            })
        })
        .collect()
}

/// The day's first moment, and the day before's, on this computer's clock.
fn days(now: &Zoned) -> Result<(Timestamp, Timestamp), ApiError> {
    let failed = |_| ApiError::internal("could not work out the day");
    let today = now.start_of_day().map_err(failed)?;
    let yesterday = now
        .yesterday()
        .and_then(|then| then.start_of_day())
        .map_err(failed)?;
    Ok((yesterday.timestamp(), today.timestamp()))
}

impl Crew {
    /// `crew.flow`.
    pub(crate) async fn flow(&self, goal: &str) -> Result<CrewFlow, ApiError> {
        let project = self
            .state()
            .goals
            .get(goal)
            .map(|found| found.project.clone())
            .ok_or_else(|| goal_not_found(goal))?;
        let (yesterday, today) = days(&Zoned::now())?;
        let (wanted, mark) = (goal.to_owned(), branch_mark(&project));
        let (read, branch) = self
            .store
            .call(move |store| {
                Ok((
                    store.crew_flow(&wanted, yesterday, today)?,
                    store.crew_mark(&mark)?,
                ))
            })
            .await?;
        // What waits for the person about the goal and is no task's.
        let asks: Vec<Timestamp> = self
            .inbox(&project)
            .await?
            .items
            .into_iter()
            .filter(|item| item.goal.as_deref() == Some(goal) && item.task.is_none())
            .map(|item| item.at)
            .collect();
        let mut flow = self.flow_of(goal, &read, &asks, Timestamp::now());
        flow.branch = branch.as_deref().and_then(from_json::<CrewBranchHealth>);
        Ok(flow)
    }

    /// The flow as the state and what was read say at `now`; without the branch.
    fn flow_of(
        &self,
        goal: &str,
        read: &CrewFlowRecord,
        asks: &[Timestamp],
        now: Timestamp,
    ) -> CrewFlow {
        let state = self.state();
        let mut queue = Waits::default();
        queue.add_many(
            read.merged,
            i128::from(read.merged_done_sum),
            read.merged_since,
        );
        let mut stages = STEPS.map(|step| (step, Waits::default()));
        for task in state.tasks.values().filter(|task| task.goal == goal) {
            if is_unlanded(task) {
                queue.add(task.settled_at.unwrap_or(task.since));
            }
            if let Some((step, since)) = stage_of(task, task.next(state.about(task, false))) {
                stages[slot(step)].1.add(since);
            }
        }
        for asked in asks {
            stages[slot(CrewFlowStep::You)].1.add(*asked);
        }
        stages[slot(CrewFlowStep::Land)].1.add_many(
            read.merged,
            i128::from(read.merged_closed_sum),
            read.merged_since,
        );
        CrewFlow {
            goal: goal.to_owned(),
            landed_today: read.landed_today,
            landed_yesterday: read.landed_yesterday,
            queue: queue.count,
            queue_since: queue.mean(),
            branch: None,
            stages: ranked(stages, now),
        }
    }

    /// What the status command of the project's merge queue said of the work branch, kept for
    /// the flow of the task's project.
    pub(in crate::crew) async fn branch_said(&self, task: &str, branch: CrewBranchState) {
        let Some(project) = self
            .state()
            .tasks
            .get(task)
            .map(|found| found.project.clone())
        else {
            return;
        };
        let health = CrewBranchHealth {
            state: branch,
            at: Timestamp::now(),
        };
        let (key, value) = (branch_mark(&project), json(&health));
        let kept = self
            .store
            .call(move |store| store.set_crew_mark(&key, &value))
            .await;
        if let Err(error) = kept {
            tracing::warn!(task, code = %error.code, "could not keep how the work branch stands");
        }
    }
}

#[cfg(test)]
mod tests {
    use jiff::SignedDuration;
    use jiff::civil::date;
    use jiff::tz::TimeZone;
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;
    use crate::crew::board::record::tests::task;

    fn at(minutes: i64) -> Timestamp {
        Timestamp::UNIX_EPOCH + SignedDuration::from_mins(minutes)
    }

    #[test]
    fn the_days_start_at_midnight_on_this_clock() {
        let now = date(2026, 3, 5)
            .at(9, 30, 0, 0)
            .to_zoned(TimeZone::fixed(jiff::tz::offset(8)))
            .unwrap();
        let (yesterday, today) = days(&now).unwrap();
        assert_eq!(yesterday.to_string(), "2026-03-03T16:00:00Z");
        assert_eq!(today.to_string(), "2026-03-04T16:00:00Z");
    }

    #[test]
    fn an_open_task_waits_at_one_stage_at_most() {
        let mut one = task("tstage");
        one.since = at(1);
        let wait = |reason: &str| serde_json::from_value(json!({"reason": reason})).unwrap();
        one.live.wait = Some(wait("seat"));
        assert_eq!(
            stage_of(&one, CrewNext::Itself),
            Some((CrewFlowStep::Start, at(1)))
        );
        one.live.wait = Some(wait("dependency"));
        assert_eq!(
            stage_of(&one, CrewNext::Itself),
            None,
            "not stuck: it waits its turn"
        );
        one.state = CrewTaskState::Done;
        assert_eq!(
            stage_of(&one, CrewNext::Lead),
            Some((CrewFlowStep::Lead, at(1)))
        );
        one.hand_in = Some(
            serde_json::from_value(json!({"state": "queued", "at": at(5).to_string()})).unwrap(),
        );
        assert_eq!(
            stage_of(&one, CrewNext::Itself),
            Some((CrewFlowStep::Queue, at(5)))
        );
        assert_eq!(
            stage_of(&one, CrewNext::You),
            Some((CrewFlowStep::You, at(1))),
            "the person first"
        );
        one.state = CrewTaskState::Working;
        one.hand_in = None;
        assert_eq!(stage_of(&one, CrewNext::Member), None);
        one.state = CrewTaskState::Closed;
        assert_eq!(stage_of(&one, CrewNext::Lead), None);
    }

    #[test]
    fn the_most_stuck_stage_is_where_most_waiting_adds_up() {
        let mut stages = STEPS.map(|step| (step, Waits::default()));
        // One for 駕駛員 since minute 0, three in the queue since minute 6: 10 against 12 at 10.
        stages[slot(CrewFlowStep::Lead)].1.add(at(0));
        for _ in 0..3 {
            stages[slot(CrewFlowStep::Queue)].1.add(at(6));
        }
        let ranked = ranked(stages, at(10));
        let steps: Vec<(CrewFlowStep, u32)> = ranked
            .iter()
            .map(|stage| (stage.step, stage.count))
            .collect();
        assert_eq!(steps, [(CrewFlowStep::Queue, 3), (CrewFlowStep::Lead, 1)]);
        assert_eq!(ranked[1].oldest, at(0));
        let mut queue = Waits::default();
        assert_eq!(queue.mean(), None);
        queue.add(at(2));
        queue.add(at(4));
        assert_eq!(queue.mean(), Some(at(3)));
    }
}
