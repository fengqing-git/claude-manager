//! Where a task sits in a team, as the board keeps it (`TeamJob::place`), and the worker
//! names the team module and the protocol use for the same member.

use cm_proto::{TeamJob, TeamMemberRef};

use super::super::board::Entry;
use super::super::scheduler::plan::WorkerKey;

impl From<&TeamMemberRef> for WorkerKey {
    fn from(member: &TeamMemberRef) -> Self {
        match member {
            TeamMemberRef::Account(account) => Self::Account(*account),
            TeamMemberRef::Agent(agent) => Self::Agent(agent.clone()),
        }
    }
}

impl From<&WorkerKey> for TeamMemberRef {
    fn from(worker: &WorkerKey) -> Self {
        match worker {
            WorkerKey::Account(account) => Self::Account(*account),
            WorkerKey::Agent(agent) => Self::Agent(agent.clone()),
        }
    }
}

/// The team and role of a task handed to a role; `None` for an old task (`is_legacy`) and
/// one from before teams.
pub(in crate::team) fn role_of(job: &TeamJob) -> Option<(&str, &str)> {
    let place = job.place.as_ref().filter(|place| !place.is_legacy)?;
    Some((place.team.as_str(), place.role.as_deref()?))
}

/// The team that owns a task, old tasks of a team included.
pub(in crate::team) fn team_of(job: &TeamJob) -> Option<&str> {
    job.place.as_ref().map(|place| place.team.as_str())
}

/// Whether a task belongs to a team rather than to its main account: counted and queued with
/// the team, and run under the team's rules.
pub(in crate::team) fn is_team_owned(job: &TeamJob) -> bool {
    role_of(job).is_some()
}

impl Entry {
    /// See [`role_of`].
    pub(in crate::team) fn role(&self) -> Option<(&str, &str)> {
        role_of(&self.job)
    }
}

/// Which queue a waiting task is in: its main account's (old tasks) or its team's.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(in crate::team) enum QueueKey {
    Leader(cm_model::InstanceId),
    Team(String),
}

impl QueueKey {
    pub(in crate::team) fn of(job: &TeamJob) -> Self {
        match role_of(job) {
            Some((team, _)) => Self::Team(team.to_owned()),
            None => Self::Leader(job.leader),
        }
    }

    /// Whether `job` is in this queue: tasks are numbered, named and counted in theirs.
    pub(in crate::team) fn holds(&self, job: &TeamJob) -> bool {
        match self {
            Self::Leader(leader) => job.leader == *leader && !is_team_owned(job),
            Self::Team(team) => role_of(job).is_some_and(|(owner, _)| owner == team),
        }
    }
}
