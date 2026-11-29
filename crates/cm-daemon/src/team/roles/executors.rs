//! Who worked on a task (執行者, `team.handoff`): one stretch per member from the task's
//! history, each with why it left, whether its conversation went on with the next member,
//! how long the next one took to be under way, and the checklist items it finished.

use cm_proto::{
    TeamExecutor, TeamHandoffView, TeamHistoryEntry, TeamMemberName, TeamMemberRef,
    TeamProgressItem, TeamProgressState, TeamReassigned, TeamWorker,
};
use jiff::Timestamp;

use super::super::Team;
use super::super::board::{is_active, is_finished};
use super::pack::{DoneMarks, member_of};

/// The run under way, which the history has only once it ends.
pub(in crate::team) struct Current {
    pub(in crate::team) worker: TeamMemberName,
    pub(in crate::team) started_at: Timestamp,
}

impl Team {
    /// `team.handoff`: the task's pack, who worked on it, and `next`, the member it would go
    /// to next (the scheduler's to say). `None` for a task of no team.
    pub(in crate::team) async fn handoff_view(
        &self,
        job: &str,
        next: Option<TeamMemberName>,
    ) -> Option<TeamHandoffView> {
        let handoff = self.handoff(job).await?;
        let history = self.history_entries(job).await.unwrap_or_default();
        let (current, has_ended) = {
            let board = self.board();
            let entry = board.get(job)?;
            let current = entry
                .job
                .run_started_at
                .filter(|_| is_active(entry.job.state))
                .zip(member_of(entry))
                .map(|(started_at, worker)| Current { worker, started_at });
            (current, is_finished(entry.job.state))
        };
        let mut executors = executors(&history, current, has_ended);
        add_steps(&mut executors, &handoff.progress, &self.done_marks(job));
        Some(TeamHandoffView {
            handoff,
            executors,
            next,
        })
    }
}

fn member(worker: &TeamWorker) -> Option<TeamMemberName> {
    let worker_ref = match (&worker.helper, &worker.agent) {
        (Some(helper), _) => TeamMemberRef::Account(*helper),
        (None, Some(agent)) => TeamMemberRef::Agent(agent.clone()),
        (None, None) => return None,
    };
    Some(TeamMemberName {
        worker: worker_ref,
        name: worker.name.clone(),
    })
}

fn millis(from: Timestamp, to: Timestamp) -> u64 {
    u64::try_from(to.duration_since(from).as_millis().max(0)).unwrap_or(u64::MAX)
}

/// Each stretch, and whether a reassignment ended it; and the stretch a reassignment just
/// ended, with when, for the next one's start.
#[derive(Default)]
struct Stretches {
    stretches: Vec<(TeamExecutor, bool)>,
    handed: Option<(usize, Timestamp)>,
}

impl Stretches {
    /// A run of `worker`: the open stretch of the same member goes on, or a new one starts.
    fn run(&mut self, worker: TeamMemberName, started_at: Timestamp, ended_at: Option<Timestamp>) {
        if let Some((index, at)) = self.handed.take() {
            self.stretches[index].0.handover_ms = Some(millis(at, started_at));
        }
        match self.stretches.last_mut() {
            Some((last, false)) if last.worker.worker == worker.worker => {
                last.to = ended_at;
                last.worker.name = worker.name;
            }
            _ => self.stretches.push((
                TeamExecutor {
                    worker,
                    from: started_at,
                    to: ended_at,
                    steps: Vec::new(),
                    left_because: None,
                    handover_ms: None,
                    context_kept: false,
                },
                false,
            )),
        }
    }

    /// The task left `from`: its open stretch ends.
    fn reassigned(&mut self, from: &TeamMemberName, reassigned: &TeamReassigned) {
        let Some(index) = self.stretches.len().checked_sub(1) else {
            return;
        };
        let (stretch, is_closed) = &mut self.stretches[index];
        if *is_closed || stretch.worker.worker != from.worker {
            return;
        }
        stretch.to = Some(reassigned.at);
        stretch.left_because = reassigned.cause;
        stretch.context_kept = !reassigned.context_lost;
        *is_closed = true;
        self.handed = Some((index, reassigned.at));
    }
}

/// The stretches, oldest first. Runs of the same member in a row are one stretch; a
/// reassignment ends it. The last one is open (`to: None`) while the task is not finished.
pub(in crate::team) fn executors(
    history: &[TeamHistoryEntry],
    current: Option<Current>,
    has_ended: bool,
) -> Vec<TeamExecutor> {
    let mut stretches = Stretches::default();
    for entry in history {
        match entry {
            TeamHistoryEntry::Attempt(attempt) => {
                if let Some(worker) = member(&attempt.worker) {
                    stretches.run(worker, attempt.started_at, Some(attempt.ended_at));
                }
            }
            TeamHistoryEntry::Reassigned(reassigned) => {
                if let Some(from) = member(&reassigned.from) {
                    stretches.reassigned(&from, reassigned);
                }
            }
            _ => {}
        }
    }
    if let Some(current) = current {
        stretches.run(current.worker, current.started_at, None);
    } else if !has_ended && let Some((last, false)) = stretches.stretches.last_mut() {
        last.to = None;
    }
    stretches
        .stretches
        .into_iter()
        .map(|(executor, _)| executor)
        .collect()
}

/// The checklist items each executor finished: done now, and marked done by that member
/// within its stretch.
pub(in crate::team) fn add_steps(
    executors: &mut [TeamExecutor],
    progress: &[TeamProgressItem],
    marks: &DoneMarks,
) {
    for (index, item) in progress.iter().enumerate() {
        if item.state != TeamProgressState::Done {
            continue;
        }
        let Some((by, at)) = marks.get(&item.text) else {
            continue;
        };
        // Within its stretch, or else its latest stretch that began before.
        let within = executors.iter().rposition(|executor| {
            executor.worker.worker == *by
                && executor.from <= *at
                && executor.to.is_none_or(|to| *at <= to)
        });
        let before = || {
            executors
                .iter()
                .rposition(|executor| executor.worker.worker == *by && executor.from <= *at)
        };
        if let Some(stretch) = within.or_else(before).map(|at| &mut executors[at]) {
            stretch
                .steps
                .push(u32::try_from(index + 1).unwrap_or(u32::MAX));
        }
    }
}
