//! What a notification of 協作 is about, and the crew's news it goes by ([`super::crew`]).

use cm_proto::{
    CrewGoal, CrewGoalState, CrewGoalWaitWhy, CrewInbox, CrewLineup, CrewTask, CrewWorker,
    TeamMemberRef,
};
use jiff::Timestamp;
use sha2::{Digest, Sha256};

use super::crew_alerts::Alert;
use super::crew_told::Told;

/// What a notification of 協作 is about.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Subject {
    Task(String),
    Goal(String),
    /// What 駕駛員 of the goal answered.
    Reply(String),
    Worker(TeamMemberRef),
    /// What the goal asks, beside what it waits for: questions, a card in its lead's chat,
    /// lineups.
    Decision(String),
    /// Threads of the goal's board handed to the person.
    Thread(String),
    Alert(Alert),
}

impl Subject {
    /// The UUID-sized subject its collapse tag is keyed by.
    pub(crate) fn id(&self) -> [u8; 16] {
        let (kind, id) = match self {
            Self::Task(id) => ("task", id.clone()),
            Self::Goal(id) => ("goal", id.clone()),
            Self::Reply(id) => ("reply", id.clone()),
            Self::Worker(worker) => ("worker", worker.key()),
            Self::Decision(id) => ("decision", id.clone()),
            Self::Thread(id) => ("thread", id.clone()),
            Self::Alert(alert) => ("alert", alert.key()),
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

    /// Its kind and id where a daemon that starts goes by what was told of it.
    pub(crate) fn kept_as(&self) -> Option<(&'static str, &str)> {
        match self {
            Self::Task(id) => Some(("task", id)),
            Self::Goal(id) => Some(("goal", id)),
            Self::Decision(id) => Some(("decision", id)),
            Self::Thread(id) => Some(("thread", id)),
            Self::Reply(_) | Self::Worker(_) | Self::Alert(_) => None,
        }
    }

    /// The one kept so.
    pub(crate) fn kept(kind: &str, id: &str) -> Option<Self> {
        let of = match kind {
            "task" => Self::Task,
            "goal" => Self::Goal,
            "decision" => Self::Decision,
            "thread" => Self::Thread,
            _ => return None,
        };
        Some(of(id.to_owned()))
    }
}

/// What of the crew's events the notifications go by.
#[derive(Debug)]
pub(crate) enum News {
    /// What earlier daemons told, before any other.
    Told(Told),
    Task(Box<CrewTask>),
    Goal(Box<CrewGoal>),
    Workers(Vec<CrewWorker>),
    ProjectRemoved(String),
    /// 駕駛員 of the goal finished a turn that read the person's words.
    Answered(String),
    Lineup(Box<CrewLineup>),
    /// What waits for the person in a project, whole.
    Inbox(Box<CrewInbox>),
    Alert(Alert),
    /// Some were missed.
    Lagged,
}

/// Whether the goal waits for the whole of its conversation to be on this computer.
pub(super) fn waits_for_records(goal: &CrewGoal) -> bool {
    let why = goal.waiting.as_ref().and_then(|waiting| waiting.why);
    goal.state == CrewGoalState::Waiting
        && matches!(
            why,
            Some(CrewGoalWaitWhy::RecordsNotMounted | CrewGoalWaitWhy::RecordsAccountStopped)
        )
}

/// Since when the task needs the person: a command 駕駛員 had first, since it became theirs too.
/// One that long waits in Claude Code's terminal, since it was last reminded of.
pub(super) fn need_since(task: &CrewTask) -> Timestamp {
    task.question.as_ref().map_or(task.since, |asked| {
        if let Some(reminded) = asked.reminded {
            return reminded.at;
        }
        asked
            .passed_on
            .as_ref()
            .map_or(asked.at, |passed| passed.at)
    })
}

/// One need of the person's: another question of the same task is another need, and so is each
/// reminder of one. The same in every daemon.
pub(crate) fn need_key(task: &CrewTask) -> String {
    match &task.question {
        Some(question) => match question.reminded {
            Some(reminded) => format!("{}:{}:{}", task.id, question.id, reminded.minutes),
            None => format!("{}:{}", task.id, question.id),
        },
        // The store keeps no more of a time than its milliseconds.
        None => {
            let since = task.since.as_millisecond();
            format!("{}:{:?}:{since}", task.id, task.state)
        }
    }
}
