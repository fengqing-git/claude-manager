//! When something of 協作 happened that a phone may hear of (remote.md, 協作的通知), from the
//! crew's own events:
//!
//! - a task newly needs the person (`next: you`), as the app's reminder has it
//!   (`features/crew/attention/needsYou.ts`): another question of the same task is another need,
//!   each is told once, and none of before the daemon started;
//! - a goal itself newly waits for the person;
//! - a member of some project newly cannot work at all;
//! - 監工 finished a turn that read the person's words, and nobody saw it;
//! - settled: take down what went out.
//!
//! What a goal waits for is kept once it was told ([`Told`]): a goal that still waits for it after
//! the daemon started again is no news, until it went on meanwhile.
//!
//! What needs the person must still do so five seconds later, as a conversation's does.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use cm_proto::{
    CrewGoal, CrewGoalState, CrewNext, CrewTask, CrewWorker, CrewWorkerState, Event, TeamMemberRef,
};
use cm_remote::api::CrewGoalNeed;
use jiff::Timestamp;
use sha2::{Digest, Sha256};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::policy::NEEDS_YOU_AFTER;
use crate::remote::crew::Crews;
use crate::remote::crew::view::need_of;

/// After 監工's turn ended, whether it was seen is looked at this much later.
const SEEN_AFTER: Duration = Duration::from_secs(2);
/// How often a crew that cannot be read yet is looked at again.
const LOOK_AGAIN: Duration = Duration::from_millis(500);
/// Needs remembered as told.
const MAX_TOLD: usize = 4000;

/// What a notification of 協作 is about.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Subject {
    Task(String),
    Goal(String),
    /// What 監工 of the goal answered.
    Reply(String),
    Worker(TeamMemberRef),
}

impl Subject {
    /// The UUID-sized subject its collapse tag is keyed by.
    pub(crate) fn id(&self) -> [u8; 16] {
        let (kind, id) = match self {
            Self::Task(id) => ("task", id.clone()),
            Self::Goal(id) => ("goal", id.clone()),
            Self::Reply(id) => ("reply", id.clone()),
            Self::Worker(worker) => ("worker", worker.key()),
        };
        let mut hash = Sha256::new();
        hash.update(b"cm crew\0");
        hash.update(kind.as_bytes());
        hash.update([0]);
        hash.update(id.as_bytes());
        let digest = hash.finalize();
        let mut subject = [0u8; 16];
        subject.copy_from_slice(&digest[..16]);
        subject
    }
}

/// What each goal was told to wait for.
pub(crate) type Told = BTreeMap<String, CrewGoalNeed>;

/// What of the crew's events the notifications go by.
#[derive(Debug)]
pub(crate) enum News {
    /// What goals waited for that an earlier daemon told, before any other.
    Told(Told),
    Task(Box<CrewTask>),
    Goal(Box<CrewGoal>),
    Workers(Vec<CrewWorker>),
    ProjectRemoved(String),
    /// 監工 of the goal finished a turn that read the person's words.
    Answered(String),
    /// Some were missed.
    Lagged,
}

/// The crew's news, out of all the daemon's events, until it stops.
pub(crate) fn follow(
    crews: &Arc<dyn Crews>,
    shutdown: CancellationToken,
) -> mpsc::UnboundedReceiver<News> {
    let (sender, receiver) = mpsc::unbounded_channel();
    let (mut events, mut answered) = (crews.events(), crews.answered());
    let crews = Arc::clone(crews);
    tokio::spawn(async move {
        let told = tokio::select! {
            () = shutdown.cancelled() => return,
            told = told_before(&crews) => told,
        };
        if sender.send(News::Told(told)).is_err() {
            return;
        }
        loop {
            let news = tokio::select! {
                () = shutdown.cancelled() => return,
                goal = answered.recv() => match goal {
                    Ok(goal) => News::Answered(goal),
                    Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => return,
                },
                event = events.recv() => match event {
                    Ok(Event::CrewTask(task)) => News::Task(task),
                    Ok(Event::CrewGoal(goal)) => News::Goal(goal),
                    Ok(Event::CrewWorkers(workers)) => News::Workers(workers),
                    Ok(Event::CrewProjectRemoved(removed)) => News::ProjectRemoved(removed.id),
                    Ok(_) => continue,
                    Err(RecvError::Lagged(_)) => News::Lagged,
                    Err(RecvError::Closed) => return,
                },
            };
            if sender.send(news).is_err() {
                return;
            }
        }
    });
    receiver
}

/// What an earlier daemon told, once the crew can be read.
async fn told_before(crews: &Arc<dyn Crews>) -> Told {
    let crew = loop {
        match crews.crew() {
            Ok(crew) => break crew,
            Err(_) => tokio::time::sleep(LOOK_AGAIN).await,
        }
    };
    match crew.phones_told().await {
        Ok(told) => told
            .and_then(|told| serde_json::from_str(&told).ok())
            .unwrap_or_default(),
        Err(error) => {
            tracing::warn!(code = %error.code, "could not read what phones were told of the crew");
            Told::default()
        }
    }
}

/// Keeps what was told, the latest, until the daemon stops.
pub(crate) fn keeper(
    crews: &Arc<dyn Crews>,
    shutdown: CancellationToken,
) -> mpsc::UnboundedSender<Told> {
    let (sender, mut receiver) = mpsc::unbounded_channel::<Told>();
    let crews = Arc::clone(crews);
    tokio::spawn(async move {
        loop {
            let mut told = tokio::select! {
                biased;
                told = receiver.recv() => match told {
                    Some(told) => told,
                    None => return,
                },
                () = shutdown.cancelled() => return,
            };
            while let Ok(later) = receiver.try_recv() {
                told = later;
            }
            let (Ok(crew), Ok(told)) = (crews.crew(), serde_json::to_string(&told)) else {
                continue;
            };
            if let Err(error) = crew.keep_phones_told(told).await {
                tracing::warn!(code = %error.code, "could not keep what phones were told of the crew");
            }
        }
    });
    sender
}

/// One need of the person's: another question of the same task is another need.
pub(crate) fn need_key(task: &CrewTask) -> String {
    match &task.question {
        Some(question) => format!("{}:{}", task.id, question.id),
        None => format!("{}:{:?}:{}", task.id, task.state, task.since),
    }
}

struct TaskNeed {
    key: String,
    project: String,
}

/// What is known of the crew, and what waits to be told.
pub(crate) struct CrewPolicy {
    started: Timestamp,
    is_seeded: bool,
    told: HashSet<String>,
    told_order: VecDeque<String>,
    tasks: HashMap<String, TaskNeed>,
    /// What each goal waits for, and its project.
    goals: HashMap<String, (CrewGoalNeed, String)>,
    /// What each goal waits for that was told, and whether that is yet to be kept.
    told_goals: Told,
    is_told_new: bool,
    /// Of it, what an earlier daemon told and this one saw nothing of yet.
    before: Told,
    /// Goals whose 監工 answered, and their projects.
    replied: HashMap<String, String>,
    workers: Option<HashMap<TeamMemberRef, CrewWorkerState>>,
    checks: BTreeMap<Subject, Instant>,
}

impl Default for CrewPolicy {
    fn default() -> Self {
        Self {
            started: Timestamp::now(),
            is_seeded: false,
            told: HashSet::new(),
            told_order: VecDeque::new(),
            tasks: HashMap::new(),
            goals: HashMap::new(),
            told_goals: Told::new(),
            is_told_new: false,
            before: Told::new(),
            replied: HashMap::new(),
            workers: None,
            checks: BTreeMap::new(),
        }
    }
}

impl CrewPolicy {
    /// How things stood as the daemon started: nothing of it is news.
    pub(crate) fn seed(&mut self, tasks: &[CrewTask], goals: &[CrewGoal]) {
        if std::mem::replace(&mut self.is_seeded, true) {
            return;
        }
        for task in tasks {
            let at = task.question.as_ref().map_or(task.since, |asked| asked.at);
            if at < self.started {
                let key = need_key(task);
                self.tell(&key);
                self.tasks.insert(
                    task.id.clone(),
                    TaskNeed {
                        key,
                        project: task.project.clone(),
                    },
                );
            }
        }
        let is_there = |id: &String| goals.iter().any(|goal| goal.id == *id);
        self.before.retain(|id, _| is_there(id));
        self.is_told_new |= self.told_goals.len() != self.before.len();
        self.told_goals.clone_from(&self.before);
        for goal in goals {
            let Some(need) = need_of(goal) else {
                continue;
            };
            let was_told = self.before.remove(&goal.id) == Some(need);
            if was_told || goal.updated_at < self.started {
                self.goals
                    .insert(goal.id.clone(), (need, goal.project.clone()));
            }
        }
    }

    /// What an earlier daemon told, before anything else is heard.
    pub(crate) fn restore(&mut self, told: Told) {
        self.told_goals.clone_from(&told);
        self.before = told;
    }

    /// What is to be kept of what was told, when that changed.
    pub(crate) fn take_told(&mut self) -> Option<Told> {
        std::mem::take(&mut self.is_told_new).then(|| self.told_goals.clone())
    }

    /// The goal went on: what it waits for next is news.
    fn went_on(&mut self, goal: &str) {
        self.before.remove(goal);
        self.is_told_new |= self.told_goals.remove(goal).is_some();
    }

    pub(crate) fn is_seeded(&self) -> bool {
        self.is_seeded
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
            self.checks.remove(&subject);
            return self.tasks.remove(&task.id).map(|_| subject);
        }
        let key = need_key(task);
        let is_known = self
            .tasks
            .get(&task.id)
            .is_some_and(|known| known.key == key);
        if !is_known {
            let at = task.question.as_ref().map_or(task.since, |asked| asked.at);
            if at < self.started {
                self.tell(&key);
            } else if !self.told.contains(&key) {
                self.checks.insert(subject, now + NEEDS_YOU_AFTER);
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
            self.checks.remove(&subject);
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
            .chain(self.told_goals.keys())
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
        self.went_on(id);
        let mut settled = vec![Subject::Reply(id.to_owned())];
        if self.goals.remove(id).is_some() {
            settled.insert(0, Subject::Goal(id.to_owned()));
        }
        for subject in &settled {
            self.checks.remove(subject);
        }
        settled
    }

    /// What the change of a goal settles.
    pub(crate) fn goal(&mut self, goal: &CrewGoal, now: Instant) -> Vec<Subject> {
        if goal.is_archived {
            return self.goal_gone(&goal.id);
        }
        let subject = Subject::Goal(goal.id.clone());
        match need_of(goal) {
            None => {
                self.checks.remove(&subject);
                let was_known = self.goals.remove(&goal.id).is_some();
                // As the daemon starts it says nothing yet: only a lead that took it up went on.
                if was_known || goal.state == CrewGoalState::Running {
                    self.went_on(&goal.id);
                }
                was_known.then_some(subject).into_iter().collect()
            }
            Some(need) => {
                let before = self
                    .goals
                    .insert(goal.id.clone(), (need, goal.project.clone()));
                let was_told = self.before.remove(&goal.id) == Some(need);
                let is_new = before.is_none_or(|(before, _)| before != need);
                if is_new && !was_told {
                    self.checks.insert(subject, now + NEEDS_YOU_AFTER);
                }
                Vec::new()
            }
        }
    }

    /// Workers that just became unavailable are looked at again; those back settle what was
    /// told. The first list says only how things are.
    pub(crate) fn workers(&mut self, workers: &[CrewWorker], now: Instant) -> Vec<Subject> {
        let states = workers
            .iter()
            .map(|worker| (worker.worker.clone(), worker.state))
            .collect();
        let Some(before) = self.workers.replace(states) else {
            return Vec::new();
        };
        let mut settled = Vec::new();
        for worker in workers {
            let was = before.get(&worker.worker);
            let was_down = was == Some(&CrewWorkerState::Unavailable);
            let is_down = worker.state == CrewWorkerState::Unavailable;
            let subject = Subject::Worker(worker.worker.clone());
            if is_down && !was_down && was.is_some() {
                self.checks.insert(subject, now + NEEDS_YOU_AFTER);
            } else if was_down && !is_down {
                self.checks.remove(&subject);
                settled.push(subject);
            }
        }
        let gone = before
            .into_keys()
            .filter(|worker| workers.iter().all(|one| one.worker != *worker))
            .map(Subject::Worker);
        for subject in gone {
            self.checks.remove(&subject);
            settled.push(subject);
        }
        settled
    }

    pub(crate) fn project_removed(&mut self, project: &str) -> Vec<Subject> {
        let mut settled = Vec::new();
        self.tasks.retain(|id, need| {
            let is_kept = need.project != project;
            if !is_kept {
                settled.push(Subject::Task(id.clone()));
            }
            is_kept
        });
        for subject in &settled {
            self.checks.remove(subject);
        }
        let of_goals = self.goals.iter().map(|(id, (_, of))| (id, of));
        let gone: HashSet<String> = of_goals
            .chain(&self.replied)
            .filter(|(_, of)| *of == project)
            .map(|(id, _)| id.clone())
            .collect();
        for id in gone {
            settled.extend(self.goal_gone(&id));
        }
        settled
    }

    pub(crate) fn answered(&mut self, goal: &str, project: &str, now: Instant) {
        self.replied.insert(goal.to_owned(), project.to_owned());
        self.checks
            .insert(Subject::Reply(goal.to_owned()), now + SEEN_AFTER);
    }

    /// What is to be told now, unless it no longer holds.
    pub(crate) fn due(&mut self, now: Instant) -> Vec<Subject> {
        let due: Vec<Subject> = self
            .checks
            .iter()
            .filter(|(_, at)| **at <= now)
            .map(|(subject, _)| subject.clone())
            .collect();
        due.into_iter()
            .filter(|subject| {
                self.checks.remove(subject);
                match subject {
                    Subject::Task(id) => {
                        let Some(key) = self.tasks.get(id).map(|need| need.key.clone()) else {
                            return false;
                        };
                        self.tell(&key)
                    }
                    Subject::Goal(id) => {
                        let Some((need, _)) = self.goals.get(id) else {
                            return false;
                        };
                        self.is_told_new |=
                            self.told_goals.insert(id.clone(), *need) != Some(*need);
                        true
                    }
                    Subject::Worker(_) | Subject::Reply(_) => self.still_holds(subject),
                }
            })
            .collect()
    }

    /// Whether what `subject` told still needs the person.
    pub(crate) fn still_holds(&self, subject: &Subject) -> bool {
        match subject {
            Subject::Task(id) => self.tasks.contains_key(id),
            Subject::Goal(id) => self.goals.contains_key(id),
            Subject::Reply(_) => true,
            Subject::Worker(worker) => self
                .workers
                .as_ref()
                .is_some_and(|workers| workers.get(worker) == Some(&CrewWorkerState::Unavailable)),
        }
    }

    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        self.checks.values().min().copied()
    }
}

#[cfg(test)]
#[path = "crew_tests.rs"]
mod tests;
