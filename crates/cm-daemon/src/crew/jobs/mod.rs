//! Host jobs of leads and members (`docs/crew.md`), and members' own background jobs: their ends
//! become news, and the person sees and stops them. Commands and output may hold secrets: kept
//! private, never logged.

mod follow;
mod member;
#[cfg(all(test, unix))]
pub(in crate::crew) mod tests;
mod view;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use cm_proto::{ApiError, CrewJob, CrewJobState, Event, MAX_CREW_JOBS};
use jiff::{SignedDuration, Timestamp};
use tokio_util::sync::CancellationToken;

pub(super) use self::follow::without_secrets;
pub(super) use self::member::JobArgs;
pub(super) use self::view::how_it_ended;
use super::Crew;
use super::directory::project_not_found;
use crate::mcp::{HostJobKey, HostJobs, StopJobError};

/// How long a lead's jobs keep this computer awake, from when the first of a stretch of them
/// running started: a server left running must not do so for good, nor one started after it.
const AWAKE_FOR: SignedDuration = SignedDuration::from_hours(12);

#[derive(Default)]
pub(super) struct Jobs {
    host: OnceLock<Arc<HostJobs>>,
    seen: Mutex<Seen>,
    /// Held by one look at the jobs at a time, so that each end is told once.
    looking: tokio::sync::Mutex<()>,
}

/// What the last looks at this computer's jobs found.
#[derive(Default)]
struct Seen {
    /// Goals whose lead runs a job that would end with its conversation, with when this stretch
    /// of its jobs running began: it goes on while one runs at every look.
    leading: HashMap<String, Timestamp>,
    /// The jobs as last told; `None` before the first look.
    told: Option<HashMap<HostJobKey, CrewJob>>,
    /// The project and goal of closed tasks that had jobs.
    closed: HashMap<String, (String, String)>,
}

impl Jobs {
    fn seen(&self) -> MutexGuard<'_, Seen> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Crew {
    /// Gives it this computer's host jobs; the daemon does so once, as it starts.
    pub(crate) fn bind_host_jobs(&self, host: Arc<HostJobs>) {
        let _ = self.jobs.host.set(host);
    }

    /// Absent in tests that bind none.
    pub(super) fn host_jobs(&self) -> Option<&Arc<HostJobs>> {
        self.jobs.host.get()
    }

    /// `crew.jobs`: the project's running ones, then the latest ended ones, newest first.
    pub(crate) async fn jobs(&self, project: &str) -> Result<Vec<CrewJob>, ApiError> {
        if self.state().project(project).is_none() {
            return Err(project_not_found(project));
        }
        let Some(host) = self.host_jobs() else {
            return Ok(Vec::new());
        };
        let mut running = Vec::new();
        let mut ended = Vec::new();
        for job in host.list().await {
            let Some(job) = self
                .crew_job(&job)
                .await
                .filter(|job| job.project == project)
            else {
                continue;
            };
            match job.state {
                CrewJobState::Running => running.push(job),
                CrewJobState::Exited | CrewJobState::Lost => ended.push(job),
            }
        }
        running.append(&mut ended);
        running.truncate(MAX_CREW_JOBS);
        Ok(running)
    }

    /// `crew.stopJob`, once its process is verified to be the job's.
    pub(crate) async fn stop_job(
        self: &Arc<Self>,
        project: &str,
        job: &str,
    ) -> Result<CrewJob, ApiError> {
        let not_found = || ApiError::not_found("job", crate::team::stream::clean(job, 60));
        let host = self.host_jobs().ok_or_else(not_found)?;
        let key: HostJobKey = job.parse().map_err(|_| not_found())?;
        let found = host.job(&key).await.ok_or_else(not_found)?;
        self.crew_job(&found)
            .await
            .filter(|job| job.project == project)
            .ok_or_else(not_found)?;
        let stopped = host.stop(&key).await.map_err(|error| match error {
            StopJobError::NotFound => not_found(),
            StopJobError::NotRunning => {
                ApiError::invalid_request("the job has ended already").with_param("reason", "ended")
            }
            StopJobError::StillRunning => {
                ApiError::invalid_request("part of the job is still running; try again")
                    .with_param("reason", "active")
            }
            StopJobError::Io(error) => {
                ApiError::internal(format!("the job could not be stopped: {error}"))
            }
        })?;
        let view = self.crew_job(&stopped).await.ok_or_else(not_found)?;
        self.events.publish(Event::CrewJob(Box::new(view.clone())));
        self.follow_jobs().await;
        Ok(view)
    }

    /// Whether the goal's lead has a job running: it is not idle then.
    pub(super) fn has_running_jobs(&self, goal: &str) -> bool {
        self.jobs.seen().leading.contains_key(goal)
    }

    /// Whether a job of the goal's lead still keeps this computer awake at `now`.
    pub(super) fn has_job_keeping_awake(&self, goal: &str, now: Timestamp) -> bool {
        self.jobs
            .seen()
            .leading
            .get(goal)
            .is_some_and(|started| now.duration_since(*started) < AWAKE_FOR)
    }

    pub(super) fn start_jobs(self: &Arc<Self>, shutdown: CancellationToken) {
        let crew = Arc::clone(self);
        tokio::spawn(async move {
            tokio::select! {
                () = shutdown.cancelled() => return,
                () = crew.stop_jobs_of_closed_tasks() => {}
            }
            loop {
                tokio::select! {
                    () = shutdown.cancelled() => return,
                    () = crew.follow_jobs() => {}
                }
                tokio::select! {
                    () = shutdown.cancelled() => return,
                    () = tokio::time::sleep(follow::EVERY) => {}
                }
            }
        });
    }

    /// Everything was erased: what is kept of jobs on this computer goes too.
    pub(super) async fn jobs_erased(&self) {
        *self.jobs.seen() = Seen::default();
        if let Some(host) = self.host_jobs() {
            host.forget_ended().await;
        }
    }
}
