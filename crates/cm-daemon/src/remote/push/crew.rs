//! When something of 協作 happened that a phone may hear of (remote.md, 協作的通知), from the
//! crew's own events:
//!
//! - a task newly needs the person (`next: you`), as the app's reminder has it
//!   (`features/crew/attention/needsYou.ts`): another question of the same task is another need,
//!   and each is told once;
//! - a goal itself newly waits for the person;
//! - a member of some project newly cannot work at all;
//! - 駕駛員 finished a turn that read the person's words, and nobody saw it;
//! - a goal asks the person something, or a lineup waits ([`super::crew_decisions`]);
//! - a thread of a goal's board is handed to the person (`crew.inbox`'s `thread`): told once
//!   for each new one, never with what was posted, taken down once none waits;
//! - something serious went wrong ([`super::crew_alerts`]);
//! - settled: take down what went out.
//!
//! What needs the person is kept once it was told ([`super::crew_told`]). What still does after the
//! daemon started again is no news then, and what none before it told is, however it ended: once
//! too often rather than never.
//!
//! What needs the person must still do so five seconds later, as a conversation's does. A goal
//! that waits for its conversations goes on by itself, mostly within seconds: that needs the
//! person once it took [`RECORDS_AFTER`].

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::time::Duration;

use cm_proto::{
    CrewGoal, CrewGoalState, CrewNext, CrewTask, CrewTaskState, CrewWorkerState, TeamMemberRef,
};
use cm_remote::api::CrewGoalNeed;
use jiff::Timestamp;
use tokio::time::Instant;

use super::crew_alerts::Alerts;
use super::crew_decisions::Decisions;
pub(crate) use super::crew_news::{News, Subject, need_key};
use super::crew_news::{need_since, waits_for_records};
use super::crew_told::Record;
pub(crate) use super::crew_told::Told;
use super::policy::NEEDS_YOU_AFTER;
use crate::remote::crew::view::need_of;

/// Lineups, board threads, workers, alerts and projects: what is not one task's or goal's wait.
#[path = "crew_needs.rs"]
mod needs;

/// After 駕駛員's turn ended, whether it was seen is looked at this much later.
const SEEN_AFTER: Duration = Duration::from_secs(2);
/// How long a goal waits for its conversations, without a break, before that is told.
pub(crate) const RECORDS_AFTER: Duration = Duration::from_secs(5 * 60);
/// Needs remembered as told.
const MAX_TOLD: usize = 4000;

struct TaskNeed {
    key: String,
    project: String,
}

/// What is known of the crew, and what waits to be told.
pub(crate) struct CrewPolicy {
    is_seeded: bool,
    /// What was told, by earlier daemons too.
    record: Record,
    /// What this one told of tasks, or took over as told.
    told: HashSet<String>,
    told_order: VecDeque<String>,
    tasks: HashMap<String, TaskNeed>,
    /// What each goal waits for, and its project; none while it only waits for its conversations
    /// and that is not told yet.
    goals: HashMap<String, (Option<CrewGoalNeed>, String)>,
    /// Of each goal that waits for its conversations, when that is told; none once it was.
    records: HashMap<String, Option<Instant>>,
    /// What each goal was told to wait for by an earlier daemon, while this one saw nothing of it.
    before: Told,
    /// Goals whose 駕駛員 answered, and their projects.
    replied: HashMap<String, String>,
    decisions: Decisions,
    /// Of each goal, its project and the board threads handed to the person, with when.
    threads: HashMap<String, (String, BTreeMap<String, Timestamp>)>,
    alerts: Alerts,
    workers: Option<HashMap<TeamMemberRef, CrewWorkerState>>,
    checks: BTreeMap<Subject, Instant>,
    /// When each task and goal came to need the person for what it does now, by what it asks;
    /// none for what an earlier daemon told.
    since: HashMap<Subject, Instant>,
}

impl Default for CrewPolicy {
    fn default() -> Self {
        Self {
            is_seeded: false,
            record: Record::new(Timestamp::now()),
            told: HashSet::new(),
            told_order: VecDeque::new(),
            tasks: HashMap::new(),
            goals: HashMap::new(),
            records: HashMap::new(),
            before: Told::new(),
            replied: HashMap::new(),
            decisions: Decisions::default(),
            threads: HashMap::new(),
            alerts: Alerts::default(),
            workers: None,
            checks: BTreeMap::new(),
            since: HashMap::new(),
        }
    }
}

impl CrewPolicy {
    /// How things stood as the daemon started: `tasks` are all that need the person now, `goals`
    /// all that are not archived. What an earlier one told of it is no news.
    pub(crate) fn seed(&mut self, tasks: &[CrewTask], goals: &[CrewGoal], now: Instant) {
        if std::mem::replace(&mut self.is_seeded, true) {
            return;
        }
        for goal in goals {
            if self.record.is_older(goal.updated_at) {
                let need = if waits_for_records(goal) {
                    Some(CrewGoalNeed::NoLead)
                } else {
                    need_of(goal)
                };
                if let Some(need) = need {
                    self.record.tell_goal(&goal.id, need);
                    self.before.insert(goal.id.clone(), need);
                }
            }
            self.goal(goal, now);
        }
        for task in tasks {
            self.task(task, now);
        }
    }

    /// What earlier daemons told, before anything else is heard.
    pub(crate) fn restore(&mut self, told: Told) {
        self.record.restore(told);
        self.before.clone_from(self.record.goals());
    }

    /// The clock says `now`.
    pub(crate) fn go_by(&mut self, now: Timestamp) {
        self.record.go_by(now);
    }

    /// Of what was told, only what is of something that `is_there` is kept.
    pub(crate) fn keep_only(&mut self, is_there: impl Fn(&Subject) -> bool) {
        self.before
            .retain(|id, _| is_there(&Subject::Goal(id.clone())));
        self.record.retain(is_there);
    }

    /// All that was told, to be kept.
    pub(crate) fn told(&self) -> Told {
        self.record.all()
    }

    /// Whether that changed since the last time.
    pub(crate) fn take_changed(&mut self) -> bool {
        self.record.take_changed()
    }

    /// The goal went on: what it waits for next is news.
    fn went_on(&mut self, goal: &str) {
        self.before.remove(goal);
        self.record.forget(&Subject::Goal(goal.to_owned()));
    }

    pub(crate) fn is_seeded(&self) -> bool {
        self.is_seeded
    }

    /// `subject` needs the person since `now`, for something they are to be told of after
    /// [`NEEDS_YOU_AFTER`].
    fn begins(&mut self, subject: Subject, now: Instant) {
        self.since.insert(subject.clone(), now);
        self.checks.insert(subject, now + NEEDS_YOU_AFTER);
    }

    /// `subject` needs the person no more.
    fn ends(&mut self, subject: &Subject) {
        self.since.remove(subject);
        self.checks.remove(subject);
    }

    fn tell(&mut self, key: &str) -> bool {
        if !self.told.insert(key.to_owned()) {
            return false;
        }
        self.told_order.push_back(key.to_owned());
        if self.told_order.len() > MAX_TOLD
            && let Some(oldest) = self.told_order.pop_front()
        {
            self.told.remove(&oldest);
        }
        true
    }

    /// What the change of a task settles.
    pub(crate) fn task(&mut self, task: &CrewTask, now: Instant) -> Option<Subject> {
        let subject = Subject::Task(task.id.clone());
        if task.next != CrewNext::You {
            if task.state == CrewTaskState::Closed {
                self.record.forget(&subject);
            }
            self.ends(&subject);
            return self.tasks.remove(&task.id).map(|_| subject);
        }
        let key = need_key(task);
        let is_known = self
            .tasks
            .get(&task.id)
            .is_some_and(|known| known.key == key);
        if !is_known {
            if self.told.contains(&key) {
                self.since.insert(subject, now);
            } else if self.record.knows(&subject, &key, need_since(task)) {
                self.tell(&key);
                self.since.remove(&subject);
            } else {
                self.begins(subject, now);
            }
            self.tasks.insert(
                task.id.clone(),
                TaskNeed {
                    key,
                    project: task.project.clone(),
                },
            );
        }
        None
    }

    /// Events were missed: `needing` are all tasks that need the person now, `goals` all that are
    /// not archived. What is of no other any more is settled.
    pub(crate) fn missed(
        &mut self,
        needing: &[CrewTask],
        goals: &[CrewGoal],
        now: Instant,
    ) -> Vec<Subject> {
        let gone: Vec<String> = self
            .tasks
            .keys()
            .filter(|id| needing.iter().all(|task| task.id != **id))
            .cloned()
            .collect();
        let mut settled = Vec::new();
        for id in gone {
            self.tasks.remove(&id);
            let subject = Subject::Task(id);
            self.ends(&subject);
            settled.push(subject);
        }
        for task in needing {
            settled.extend(self.task(task, now));
        }
        let is_gone = |id: &String| goals.iter().all(|goal| goal.id != *id);
        let gone: HashSet<String> = self
            .goals
            .keys()
            .chain(self.replied.keys())
            .chain(self.record.goals().keys())
            .chain(self.decisions.goals().map(|(goal, _)| goal))
            .chain(self.threads.keys())
            .filter(|id| is_gone(id))
            .cloned()
            .collect();
        for id in gone {
            settled.extend(self.goal_gone(&id));
        }
        for goal in goals {
            settled.extend(self.goal(goal, now));
        }
        settled
    }

    /// The goal is archived, or is no more.
    fn goal_gone(&mut self, id: &str) -> Vec<Subject> {
        self.replied.remove(id);
        self.records.remove(id);
        self.went_on(id);
        let mut settled = vec![Subject::Reply(id.to_owned())];
        if self.goals.remove(id).is_some() {
            settled.insert(0, Subject::Goal(id.to_owned()));
        }
        let decision = Subject::Decision(id.to_owned());
        let thread = Subject::Thread(id.to_owned());
        self.record.forget(&decision);
        self.record.forget(&thread);
        if self.decisions.remove(id) {
            settled.push(decision);
        }
        if self.threads.remove(id).is_some() {
            settled.push(thread);
        }
        for subject in &settled {
            self.ends(subject);
        }
        settled
    }

    /// What the change of a goal settles.
    pub(crate) fn goal(&mut self, goal: &CrewGoal, now: Instant) -> Vec<Subject> {
        if goal.is_archived {
            return self.goal_gone(&goal.id);
        }
        let mut settled = self.waits(goal, now);
        let (subject, record) = (Subject::Decision(goal.id.clone()), &self.record);
        let knows = |key: &str, at| record.knows(&subject, key, at);
        let change = self.decisions.goal(goal, knows);
        settled.extend(self.decided(&goal.id, change, now));
        settled
    }

    /// What the change of what a goal waits for settles.
    fn waits(&mut self, goal: &CrewGoal, now: Instant) -> Vec<Subject> {
        let subject = Subject::Goal(goal.id.clone());
        let need = self.need(goal, now);
        let before = if need.is_some() || self.records.contains_key(&goal.id) {
            self.goals
                .insert(goal.id.clone(), (need, goal.project.clone()))
        } else {
            self.goals.remove(&goal.id)
        };
        let before = before.and_then(|(before, _)| before);
        match need {
            None => {
                self.ends(&subject);
                // As the daemon starts it says nothing yet: only a lead that took it up went on.
                if before.is_some() || goal.state == CrewGoalState::Running {
                    self.went_on(&goal.id);
                }
                before.map(|_| subject).into_iter().collect()
            }
            Some(need) => {
                let was_told = self.before.remove(&goal.id) == Some(need);
                if before != Some(need) && !was_told {
                    self.begins(subject, now);
                }
                Vec::new()
            }
        }
    }

    /// What the goal needs the person for now. A wait for its conversations is as one for a lead
    /// once it was told, by an earlier daemon too; until then only what else it needs counts.
    fn need(&mut self, goal: &CrewGoal, now: Instant) -> Option<CrewGoalNeed> {
        if !waits_for_records(goal) {
            self.records.remove(&goal.id);
            return need_of(goal);
        }
        let was_told = self.before.get(&goal.id) == Some(&CrewGoalNeed::NoLead);
        let told_at = self
            .records
            .entry(goal.id.clone())
            .or_insert((!was_told).then_some(now + RECORDS_AFTER));
        if told_at.is_none() {
            return Some(CrewGoalNeed::NoLead);
        }
        need_of(&CrewGoal {
            waiting: None,
            ..goal.clone()
        })
    }

    /// Goals that waited for their conversations until `now` need the person for it.
    fn records_due(&mut self, now: Instant) {
        for (id, told_at) in &mut self.records {
            if told_at.is_none_or(|at| at > now) {
                continue;
            }
            *told_at = None;
            if let Some((need, _)) = self.goals.get_mut(id) {
                *need = Some(CrewGoalNeed::NoLead);
            }
            let subject = Subject::Goal(id.clone());
            self.since.insert(subject.clone(), now);
            self.checks.insert(subject, now);
        }
    }

    /// What is to be told now, unless it no longer holds.
    pub(crate) fn due(&mut self, now: Instant) -> Vec<Subject> {
        self.records_due(now);
        let due: Vec<Subject> = self
            .checks
            .iter()
            .filter(|(_, at)| **at <= now)
            .map(|(subject, _)| subject.clone())
            .collect();
        due.into_iter()
            .filter(|subject| {
                self.checks.remove(subject);
                self.still_holds(subject) && self.tells(subject)
            })
            .collect()
    }

    /// What `subject` needs now is told: whether it was not yet.
    fn tells(&mut self, subject: &Subject) -> bool {
        let keys = match subject {
            Subject::Task(id) => {
                let Some(key) = self.tasks.get(id).map(|need| need.key.clone()) else {
                    return false;
                };
                if !self.tell(&key) {
                    return false;
                }
                BTreeSet::from([key])
            }
            Subject::Goal(id) => {
                if let Some((Some(need), _)) = self.goals.get(id) {
                    self.record.tell_goal(id, *need);
                }
                return true;
            }
            Subject::Decision(id) => self.decisions.waiting(id),
            Subject::Thread(id) => self.threads_waiting(id),
            Subject::Worker(_) | Subject::Reply(_) | Subject::Alert(_) => return true,
        };
        self.record.tell(subject.clone(), keys);
        true
    }

    /// Whether what `subject` told still needs the person.
    pub(crate) fn still_holds(&self, subject: &Subject) -> bool {
        match subject {
            Subject::Task(id) => self.tasks.contains_key(id),
            Subject::Goal(id) => self.goals.get(id).is_some_and(|(need, _)| need.is_some()),
            Subject::Decision(id) => self.decisions.has(id),
            Subject::Thread(id) => self.threads.contains_key(id),
            Subject::Reply(_) | Subject::Alert(_) => true,
            Subject::Worker(worker) => self
                .workers
                .as_ref()
                .is_some_and(|workers| workers.get(worker) == Some(&CrewWorkerState::Unavailable)),
        }
    }

    /// Whether what `subject` needs now is yet to be told.
    pub(crate) fn will_tell(&self, subject: &Subject) -> bool {
        self.checks.contains_key(subject)
    }

    /// Since when `subject` has needed the person for what it does now, unless an earlier daemon
    /// told it.
    pub(crate) fn since(&self, subject: &Subject) -> Option<Instant> {
        self.since.get(subject).copied()
    }

    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        let records = self.records.values().flatten();
        self.checks.values().chain(records).min().copied()
    }
}

#[cfg(test)]
#[path = "crew_tests.rs"]
mod tests;
