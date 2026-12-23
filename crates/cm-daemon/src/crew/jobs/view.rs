//! A host job as the crew's person and lead see it.

use cm_proto::{CrewJob, CrewJobState};

use crate::crew::Crew;
use crate::mcp::{EndCause, HostJob, HostJobKind, HostJobState, JobOwner};

/// What a `run` call left running has no command of its own to show.
const LEFT_RUNNING: &str = "(left running by a command)";

impl Crew {
    /// The job with its project, goal and task, while the crew has them.
    pub(super) async fn crew_job(&self, job: &HostJob) -> Option<CrewJob> {
        let owner = job.owner.as_ref()?;
        let (project, goal) = self.place_of(owner).await?;
        let task = match owner {
            JobOwner::Lead { .. } => None,
            JobOwner::Member { task } => Some(task.clone()),
        };
        // What it started and left behind still runs, and can be stopped.
        let is_running = job.state == HostJobState::Running || job.is_lingering;
        let state = match job.state {
            _ if is_running => CrewJobState::Running,
            HostJobState::Lost => CrewJobState::Lost,
            HostJobState::Running | HostJobState::Exited => CrewJobState::Exited,
        };
        let command = if job.kind == HostJobKind::Run {
            LEFT_RUNNING.to_owned()
        } else {
            job.command.clone()
        };
        Some(CrewJob {
            id: job.key.to_string(),
            project,
            goal: Some(goal),
            task,
            command,
            is_detached: job.kind == HostJobKind::Detached,
            state,
            exit_code: (!is_running).then(|| exit_code(job)).flatten(),
            is_stopped: !is_running && job.cause.is_some(),
            started_at: job.started_at,
            ended_at: job.ended_at.filter(|_| !is_running),
            tail: (!job.tail.is_empty()).then(|| job.tail.clone()),
            pid: Some(job.pid),
            // The daemon's own log: an account's is in that account's folder.
            log: job
                .log
                .as_ref()
                .filter(|_| job.instance.is_none())
                .map(|log| log.display().to_string()),
        })
    }

    /// The project and goal the owner belongs to.
    pub(super) async fn place_of(&self, owner: &JobOwner) -> Option<(String, String)> {
        match owner {
            JobOwner::Lead { goal } => {
                let project = self.state().goals.get(goal)?.project.clone();
                Some((project, goal.clone()))
            }
            JobOwner::Member { task } => {
                let open = self
                    .state()
                    .tasks
                    .get(task)
                    .map(|task| (task.project.clone(), task.goal.clone()));
                if open.is_some() {
                    return open;
                }
                let known = self.jobs.seen().closed.get(task).cloned();
                if known.is_some() {
                    return known;
                }
                let closed = self.closed_task(task).await.ok()?;
                let place = (closed.project, closed.goal);
                self.jobs.seen().closed.insert(task.clone(), place.clone());
                Some(place)
            }
        }
    }
}

/// As a shell tells it: 128 and the signal for one a signal ended.
pub(super) fn exit_code(job: &HostJob) -> Option<i32> {
    job.exit_code
        .or_else(|| job.signal.map(|signal| signal.saturating_add(128)))
}

/// How a job that no longer runs ended, in plain words.
pub(in crate::crew) fn how_it_ended(job: &HostJob) -> String {
    match (job.cause, job.exit_code, job.signal) {
        (Some(EndCause::Stopped), ..) => "it was stopped".to_owned(),
        (Some(EndCause::ConnectionEnded), ..) => "it was stopped as its session ended".to_owned(),
        (None, Some(code), _) => format!("it ended with exit code {code}"),
        (None, None, Some(signal)) => format!("signal {signal} ended it"),
        (None, None, None) => "it ended, and how is not known".to_owned(),
    }
}
