//! A goal's final acceptance with its acceptance matrix (驗收矩陣, `docs/team-dispatch.md`
//! 〈驗收矩陣〉, part B3): every cell, Linux cells in the git account's Linux and this computer's
//! in a check worktree of their own, then the project's final checks no cell names; the results
//! kept and announced. Setting a matrix (the person's `teams.setGoalMatrix`, 監工's
//! `set_matrix`) is checked here too. The protocol side is `crate::teams::matrix`; the
//! integration branch's final step (`team::integration`) runs this, hands out one debugging
//! task per platform that failed and tells 監工.

pub(in crate::team) mod cells;
mod remind;
mod run;
mod set;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use cm_proto::{TeamCheckResult, TeamMatrixCell, TeamMatrixResult, WorkPlatform};
use cm_store::TeamGoalRecord;
use tokio::time::Instant;

use super::Team;

/// 監工 sets a goal's matrix at most this often an hour.
pub(in crate::team) const MAX_LEAD_SETS_PER_HOUR: usize = 10;
const HOUR: Duration = Duration::from_secs(60 * 60);

/// What one final acceptance found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::team) struct FinalRun {
    /// As `lastCheck.results` keeps them: with a matrix, every cell's, in the matrix's order.
    pub(in crate::team) results: Vec<TeamCheckResult>,
    /// With a matrix: each cell's result, kept as the goal's (`teams.goalMatrix`); empty
    /// without one.
    pub(in crate::team) matrix: Vec<TeamMatrixResult>,
    /// Without a matrix, phase 2's rule: no check failed or ran out of time. With one, every
    /// cell passed.
    pub(in crate::team) is_passed: bool,
    /// The Linux checks worktree, when checks ran in it.
    pub(in crate::team) worktree: Option<PathBuf>,
    /// Why it could not run: a worktree could not be made, or a check could not start. Nothing
    /// is kept then, and it runs again later.
    pub(in crate::team) halted: Option<String>,
}

impl FinalRun {
    fn halted(problem: String) -> Self {
        Self {
            halted: Some(problem),
            ..Self::default()
        }
    }
}

/// What the matrices hold while the daemon runs.
#[derive(Debug, Default)]
pub(in crate::team) struct Matrices {
    /// 監工's `set_matrix` calls in the last hour, by goal.
    sets: Mutex<HashMap<String, VecDeque<Instant>>>,
    /// The goals and platforms 監工 heard have no cell.
    told: Mutex<HashSet<(String, WorkPlatform)>>,
    /// In tests, while set: what the goal's task limit says, and every count it was asked.
    #[cfg(test)]
    budget: Mutex<Option<(Option<String>, Vec<usize>)>>,
}

impl Matrices {
    /// Whether 監工 may set `goal`'s matrix again: fewer than [`MAX_LEAD_SETS_PER_HOUR`] of its
    /// calls that were taken in the last hour.
    pub(in crate::team) fn has_room(&self, goal: &str, now: Instant) -> bool {
        let mut sets = self.sets.lock().unwrap_or_else(PoisonError::into_inner);
        recent(&mut sets, goal, now).len() < MAX_LEAD_SETS_PER_HOUR
    }

    /// Counts a `set_matrix` of `goal` that was taken (its cells passed the checks).
    pub(in crate::team) fn count_set(&self, goal: &str, now: Instant) {
        let mut sets = self.sets.lock().unwrap_or_else(PoisonError::into_inner);
        recent(&mut sets, goal, now).push_back(now);
    }

    /// Of `platforms`, those 監工 has not heard about for `goal` yet; from now on it has.
    pub(in crate::team) fn not_told(
        &self,
        goal: &str,
        platforms: impl IntoIterator<Item = WorkPlatform>,
    ) -> Vec<WorkPlatform> {
        let mut told = self.told.lock().unwrap_or_else(PoisonError::into_inner);
        platforms
            .into_iter()
            .filter(|platform| told.insert((goal.to_owned(), *platform)))
            .collect()
    }

    /// The goal's task limit says `refusal` from now on, in tests.
    #[cfg(all(test, unix))]
    pub(in crate::team) fn say_budget(&self, refusal: Option<String>) {
        *self.budget.lock().unwrap_or_else(PoisonError::into_inner) = Some((refusal, Vec::new()));
    }

    /// The counts the goal's task limit was asked about, in tests.
    #[cfg(all(test, unix))]
    pub(in crate::team) fn budget_asked(&self) -> Vec<usize> {
        self.budget
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|(_, asked)| asked.clone())
            .unwrap_or_default()
    }

    /// What the test says the goal's task limit answers `adding`, while it says anything.
    #[cfg(test)]
    pub(in crate::team) fn budget_said(&self, adding: usize) -> Option<Option<String>> {
        let mut budget = self.budget.lock().unwrap_or_else(PoisonError::into_inner);
        let (refusal, asked) = budget.as_mut()?;
        asked.push(adding);
        Some(refusal.clone())
    }
}

/// `goal`'s calls in the hour before `now`; other goals' older than that are forgotten.
fn recent<'a>(
    sets: &'a mut HashMap<String, VecDeque<Instant>>,
    goal: &str,
    now: Instant,
) -> &'a mut VecDeque<Instant> {
    sets.retain(|_, calls| {
        calls
            .back()
            .is_some_and(|last| now.duration_since(*last) < HOUR)
    });
    let calls = sets.entry(goal.to_owned()).or_default();
    while calls
        .front()
        .is_some_and(|at| now.duration_since(*at) >= HOUR)
    {
        calls.pop_front();
    }
    calls
}

impl Team {
    /// The git repository a goal's matrix belongs to: the one around its folder, as
    /// `create_tasks` finds it; the folder itself when that cannot be told now.
    pub(in crate::team) async fn goal_repository(&self, goal: &TeamGoalRecord) -> String {
        let Some(team) = self.role_team(&goal.team).await else {
            return goal.folder.clone();
        };
        match self.team_repository(&team, Path::new(&goal.folder)).await {
            Ok(repository) => repository.display().to_string(),
            Err(_) => goal.folder.clone(),
        }
    }

    /// The goal as the store keeps it.
    pub(in crate::team) async fn goal_record(&self, goal: &str) -> Option<TeamGoalRecord> {
        let id = goal.to_owned();
        self.store
            .call(move |store| store.team_goal(&id))
            .await
            .ok()
            .flatten()
    }

    /// The cells of `goal`'s matrix when `repository` is the goal's own; none otherwise (its
    /// other repositories' final acceptance is phase 2's).
    pub(in crate::team) async fn matrix_cells(
        &self,
        goal: &str,
        repository: &str,
    ) -> Vec<TeamMatrixCell> {
        let id = goal.to_owned();
        let kept = self
            .store
            .call(move |store| store.team_goal_matrix(&id))
            .await
            .unwrap_or_else(|error| {
                tracing::warn!(goal, code = %error.code, "could not read a goal's matrix");
                None
            });
        let cells = kept
            .map(|record| crate::teams::matrix::matrix_view(record).cells)
            .unwrap_or_default();
        if cells.is_empty() {
            return cells;
        }
        match self.goal_record(goal).await {
            Some(record) if self.goal_repository(&record).await == repository => cells,
            _ => Vec::new(),
        }
    }

    /// Whether `goal`'s final acceptance in `repository` runs anything: its matrix's cells, or
    /// the project's final checks (those marked `task` when none is marked `final`).
    pub(in crate::team) async fn has_final_checks(
        &self,
        team: &str,
        repository: &str,
        goal: &str,
    ) -> bool {
        let list = self.project_checks(team, repository).await;
        let matrix = self.matrix_cells(goal, repository).await;
        match cells::effective(&list, &matrix, &crate::teams::matrix::runnable_platforms()) {
            Some(planned) => !planned.is_empty(),
            None => {
                !super::checks::list::for_site(&list, cm_proto::TeamCheckWhen::Final).is_empty()
            }
        }
    }
}
