//! Looking at this computer's jobs and build queue every few seconds: ends become news for the
//! lead and wake the member of a detached one, changes are told to the app, and tasks show their
//! place in the build queue.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use cm_proto::{CrewTaskState, Event};
use jiff::Timestamp;

use super::view::{exit_code, how_it_ended};
use crate::crew::Crew;
use crate::crew::news::News;
use crate::mcp::{EndCause, HostJob, HostJobKind, HostJobState, HostJobs, JobOwner};

pub(super) const EVERY: Duration = Duration::from_secs(5);
/// Most of a command that its news repeats.
const MAX_COMMAND_CHARS: usize = 300;
/// In place of a line of a job's that looks like it holds a secret.
const LEFT_OUT: &str = "(a line that looks like it holds a secret is left out)";

impl Crew {
    /// One look at the jobs of this computer.
    pub(in crate::crew) async fn follow_jobs(self: &Arc<Self>) {
        let crew = Arc::clone(self);
        // An end is told and noted as told together, whatever cuts the loop or the call.
        self.finish(async move { crew.look_at_jobs().await }).await;
    }

    async fn look_at_jobs(self: &Arc<Self>) {
        let _looking = self.jobs.looking.lock().await;
        let Some(host) = self.host_jobs().cloned() else {
            return;
        };
        let jobs = host.list().await;
        {
            let mut seen = self.jobs.seen();
            seen.leading = leading(&jobs, &seen.leading);
        }
        self.tell_job_changes(&jobs).await;
        for job in host.unreported_ends().await {
            self.report_end(&host, job).await;
        }
        self.note_build_queue(&host).await;
    }

    /// Publishes `crew.job` for what is new or changed since the last look.
    async fn tell_job_changes(&self, jobs: &[HostJob]) {
        let mut now = HashMap::new();
        for job in jobs {
            if let Some(view) = self.crew_job(job).await {
                now.insert(job.key.clone(), view);
            }
        }
        let changed: Vec<_> = {
            let mut seen = self.jobs.seen();
            let changed = match &seen.told {
                // The app asks for the list as it opens.
                None => Vec::new(),
                Some(before) => now
                    .iter()
                    .filter(|(key, view)| before.get(*key) != Some(*view))
                    .map(|(_, view)| view.clone())
                    .collect(),
            };
            seen.told = Some(now);
            changed
        };
        for view in changed {
            self.events.publish(Event::CrewJob(Box::new(view)));
        }
    }

    /// Tells the goal's lead of a job that ended, once; a member's detached one wakes its task.
    async fn report_end(self: &Arc<Self>, host: &Arc<HostJobs>, job: HostJob) {
        if let Some(owner) = &job.owner
            && let Some((_, goal)) = self.place_of(owner).await
            && self.state().goals.contains_key(&goal)
        {
            let task = match owner {
                JobOwner::Lead { .. } => None,
                JobOwner::Member { task } => Some(task.clone()),
            };
            // The lead hears of its own at once; of a member's, only when nobody else will:
            // its member settled, and the job was not just stopped along with its session.
            let wakes = match &task {
                None => true,
                Some(task) => job.cause != Some(EndCause::ConnectionEnded) && self.is_settled(task),
            };
            let mut tail = without_secrets(&job.tail);
            if job.cause.is_some() {
                tail.push_str(&format!("\n[Claude Manager: {}]", how_it_ended(&job)));
            }
            if let Some(task) = &task
                && job.kind == HostJobKind::Detached
                && job.cause != Some(EndCause::ConnectionEnded)
            {
                self.wake_for_job(task, &job).await;
            }
            let news = News::JobEnded {
                job: job.id.clone(),
                command: without_secrets(&crate::team::stream::clean(
                    &job.command,
                    MAX_COMMAND_CHARS,
                )),
                task,
                exit_code: exit_code(&job),
                is_stopped: job.cause.is_some(),
                tail,
            };
            self.tell(&goal, news, wakes).await;
        }
        host.mark_reported(&job.key).await;
    }

    fn is_settled(&self, task: &str) -> bool {
        self.state()
            .tasks
            .get(task)
            .is_some_and(|task| matches!(task.state, CrewTaskState::Done | CrewTaskState::Stopped))
    }

    /// Keeps each task's place in the line for the build slots, first being 1.
    async fn note_build_queue(&self, host: &Arc<HostJobs>) {
        let queue = host.build_queue().await;
        let mut places: HashMap<String, u32> = HashMap::new();
        for (index, entry) in queue.queued.into_iter().enumerate() {
            if let Some(JobOwner::Member { task }) = entry.owner {
                let place = u32::try_from(index + 1).unwrap_or(u32::MAX);
                places.entry(task).or_insert(place);
            }
        }
        let changed: Vec<String> = {
            let mut state = self.state();
            state
                .tasks
                .values_mut()
                .filter_map(|task| {
                    let place = places.get(&task.id).copied();
                    (task.live.build_queue != place).then(|| {
                        task.live.build_queue = place;
                        task.id.clone()
                    })
                })
                .collect()
        };
        for task in changed {
            self.publish_activity(&task);
        }
    }
}

/// The goals whose lead runs a job that would end with its conversation, each with when this
/// stretch of its jobs running began: when the earliest of them started, as it was at the look
/// before (`before`) while one ran then. Starting another, and stopping the first after, must not
/// keep the computer awake for longer; once none runs, the next one begins a stretch anew.
fn leading(jobs: &[HostJob], before: &HashMap<String, Timestamp>) -> HashMap<String, Timestamp> {
    let mut leading = HashMap::new();
    for job in jobs {
        if let Some(JobOwner::Lead { goal }) = &job.owner
            && job.kind == HostJobKind::Job
            && job.state == HostJobState::Running
        {
            let began = before.get(goal).copied().unwrap_or(job.started_at);
            let earliest = leading.entry(goal.clone()).or_insert(began);
            *earliest = job.started_at.min(*earliest);
        }
    }
    leading
}

/// What a job ran or printed, as the lead is told it: the lead may be another account's Claude,
/// so a line that looks like it holds a secret is left out, as a hand-in's reason leaves it out.
pub(in crate::crew) fn without_secrets(text: &str) -> String {
    crate::teams::secrets::marked(text.lines())
        .into_iter()
        .map(|(line, is_secret)| if is_secret { LEFT_OUT } else { line })
        .collect::<Vec<_>>()
        .join("\n")
}
