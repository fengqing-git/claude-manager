//! The scheduling rules as `docs/protocol.md`〈工單〉 states them, kept by the test on its
//! own: what should start whenever a worker frees up. Priorities and ranks come from the
//! daemon (moving a task changes them); where each task stands comes from what the test did.

use std::collections::HashMap;

use cm_proto::{TeamJob, TeamPriority, TeamWorkerKind};

/// A worker as the test knows it, in the order the main account lists them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worker {
    pub key: String,
    /// `account` or `codex`.
    pub kind: TeamWorkerKind,
    pub cap: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stand {
    /// Waiting; `pinned` to the worker it went back to.
    Waiting {
        pinned: Option<String>,
    },
    Active {
        worker: String,
    },
    Review {
        worker: String,
    },
    Done,
}

#[derive(Debug, Default)]
pub struct Model {
    pub stands: HashMap<String, Stand>,
    pub workers: Vec<Worker>,
    pub leader_cap: usize,
}

impl Model {
    pub fn active_on(&self, worker: &str) -> usize {
        self.stands
            .values()
            .filter(|stand| matches!(stand, Stand::Active { worker: on } if on == worker))
            .count()
    }

    pub fn active(&self) -> usize {
        self.stands
            .values()
            .filter(|stand| matches!(stand, Stand::Active { .. }))
            .count()
    }

    /// What one pass starts, given the daemon's view of each task's priority, rank,
    /// eligibility and dependencies: `(task, worker)` in the order the pass takes them.
    pub fn predict(&self, jobs: &[TeamJob]) -> Vec<(String, String)> {
        let by_id: HashMap<&str, &TeamJob> =
            jobs.iter().map(|job| (job.id.as_str(), job)).collect();
        let mut waiting: Vec<&TeamJob> = jobs
            .iter()
            .filter(|job| matches!(self.stands.get(&job.id), Some(Stand::Waiting { .. })))
            .collect();
        waiting.sort_by_key(|job| (order(job.priority), job.rank, job.id.clone()));
        let mut active: HashMap<String, usize> = self
            .workers
            .iter()
            .map(|worker| (worker.key.clone(), self.active_on(&worker.key)))
            .collect();
        let mut total = self.active();
        let mut starts = Vec::new();
        for job in waiting {
            let is_blocked = job.depends_on.iter().any(|dependency| {
                by_id.contains_key(dependency.as_str())
                    && self.stands.get(dependency) != Some(&Stand::Done)
            });
            if is_blocked || total >= self.leader_cap {
                continue;
            }
            let pinned = match self.stands.get(&job.id) {
                Some(Stand::Waiting { pinned }) => pinned.clone(),
                _ => None,
            };
            let mut candidates: Vec<&Worker> = self
                .workers
                .iter()
                .filter(|worker| match &pinned {
                    Some(pinned) => *pinned == worker.key,
                    None => fits(job, worker),
                })
                .filter(|worker| active[&worker.key] < worker.cap)
                .collect();
            // The least busy first; the listed order breaks ties.
            candidates.sort_by_key(|worker| active[&worker.key]);
            if let Some(worker) = candidates.first() {
                *active.get_mut(&worker.key).unwrap() += 1;
                total += 1;
                starts.push((job.id.clone(), worker.key.clone()));
            }
        }
        starts
    }
}

fn order(priority: TeamPriority) -> u8 {
    match priority {
        TeamPriority::Urgent => 0,
        TeamPriority::High => 1,
        TeamPriority::Normal => 2,
        TeamPriority::Low => 3,
    }
}

fn fits(job: &TeamJob, worker: &Worker) -> bool {
    let eligibility = &job.eligibility;
    if eligibility.is_anyone() {
        return true;
    }
    match worker.kind {
        TeamWorkerKind::Account => {
            eligibility
                .accounts
                .iter()
                .any(|account| account.to_string() == worker.key)
                || eligibility.kinds.contains(&TeamWorkerKind::Account)
        }
        kind => eligibility.agents.contains(&worker.key) || eligibility.kinds.contains(&kind),
    }
}
