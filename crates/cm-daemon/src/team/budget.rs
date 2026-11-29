//! A team's budgets as the scheduler and 監工's tools hold to them (`docs/team-dispatch.md`
//! 〈預算〉, part A3): the hours its task runs add up to since this computer's local midnight
//! (`dailyRunHours`: once used, no run of its tasks starts before the next midnight,
//! `waiting.reason: budget_reached`), and the tasks 監工 may hand out in one goal
//! (`goalMaxTasks`: `create_tasks` and `delegate` refuse beyond it). The settings themselves are
//! `crate::teams::budgets`.

use std::collections::HashMap;

use cm_proto::{Team as RoleTeam, TeamHistoryEntry};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};

use super::Team;
use super::board::Board;
use super::scheduler::roles::TeamView;

/// The local day `now` falls in, in `zone`: its first moment and the next day's. Where a time
/// change skips midnight, the day starts at its first moment.
pub(in crate::team) fn local_day(now: Timestamp, zone: &TimeZone) -> (Timestamp, Timestamp) {
    let zoned = now.to_zoned(zone.clone());
    let start = zoned.start_of_day().map_or(now, |start| start.timestamp());
    let next = zoned
        .tomorrow()
        .and_then(|tomorrow| tomorrow.start_of_day())
        .map_or(
            now.checked_add(jiff::SignedDuration::from_hours(24))
                .unwrap_or(now),
            |next| next.timestamp(),
        );
    (start, next)
}

/// What each team's task runs used of today, in memory: the runs that ended, read from their
/// history once a day (at the first pass that needs it after the daemon starts, and after each
/// midnight) and added to as runs end. Runs under way are read off the board.
#[derive(Debug, Default)]
pub(in crate::team) struct Ledger {
    books: HashMap<String, Book>,
}

#[derive(Debug, Default)]
struct Book {
    /// The start of the day last read from the history.
    read: Option<Timestamp>,
    /// The runs that ended, by task and start, with their end: those read, and those that
    /// ended here since (also while the day was being read).
    runs: HashMap<(String, Timestamp), Timestamp>,
}

/// How long a team whose day was never read keeps the runs that end, at most.
const UNREAD_KEPT: SignedDuration = SignedDuration::from_hours(48);

impl Ledger {
    /// Whether `team`'s day that starts at `start` was read from the history.
    pub(in crate::team) fn knows(&self, team: &str, start: Timestamp) -> bool {
        self.books
            .get(team)
            .is_some_and(|book| book.read == Some(start))
    }

    /// Takes `runs` (task, start, end) as what the history says of `team`'s day that starts at
    /// `start`, with the runs that ended here meanwhile; runs that ended before it go.
    pub(in crate::team) fn read(
        &mut self,
        team: &str,
        start: Timestamp,
        runs: impl IntoIterator<Item = (String, Timestamp, Timestamp)>,
    ) {
        let book = self.books.entry(team.to_owned()).or_default();
        book.runs.extend(
            runs.into_iter()
                .map(|(job, started, ended)| ((job, started), ended)),
        );
        book.runs.retain(|_, ended| *ended >= start);
        book.read = Some(start);
    }

    /// A run of task `job` of `team` ended; one the history holds already counts once.
    pub(in crate::team) fn ended(
        &mut self,
        team: &str,
        job: &str,
        started: Timestamp,
        ended: Timestamp,
    ) {
        let book = self.books.entry(team.to_owned()).or_default();
        let floor = book
            .read
            .unwrap_or_else(|| ended.checked_sub(UNREAD_KEPT).unwrap_or(Timestamp::MIN));
        book.runs.retain(|_, kept| *kept >= floor);
        book.runs.insert((job.to_owned(), started), ended);
    }

    /// Task `job` is gone, and its runs with its history.
    pub(in crate::team) fn forget(&mut self, job: &str) {
        for book in self.books.values_mut() {
            book.runs.retain(|(run_job, _), _| run_job != job);
        }
    }

    /// The seconds `team`'s runs used from `start` to `now`: those that ended and those under
    /// way (`running`: task and start), each counted for itself, a run that began before
    /// `start` only from then.
    pub(in crate::team) fn used(
        &self,
        team: &str,
        start: Timestamp,
        now: Timestamp,
        running: &[(String, Timestamp)],
    ) -> i64 {
        let empty = HashMap::new();
        let runs = self.books.get(team).map_or(&empty, |book| &book.runs);
        let ended: i64 = runs
            .iter()
            .map(|((_, started), ended)| overlap(*started, *ended, start, now))
            .sum();
        let under_way: i64 = running
            .iter()
            .filter(|(job, started)| !runs.contains_key(&(job.clone(), *started)))
            .map(|(_, started)| overlap(*started, now, start, now))
            .sum();
        (ended + under_way) / 1000
    }
}

/// The milliseconds `[started, ended]` and `[from, to]` share.
fn overlap(started: Timestamp, ended: Timestamp, from: Timestamp, to: Timestamp) -> i64 {
    let begins = started.max(from);
    let ends = ended.min(to);
    if ends <= begins {
        return 0;
    }
    ends.duration_since(begins)
        .as_millis()
        .try_into()
        .unwrap_or(i64::MAX)
}

/// The runs of `team`'s tasks under way on the board: task and start.
fn running(board: &Board, team: &str) -> Vec<(String, Timestamp)> {
    board
        .entries()
        .filter(|entry| entry.role().is_some_and(|(found, _)| found == team))
        .filter(|entry| entry.wish.is_some() && entry.job.run_ended_at.is_none())
        .filter_map(|entry| Some((entry.job.id.clone(), entry.job.run_started_at?)))
        .collect()
}

/// When a team whose runs used `used` seconds of its `hours` today may start runs again: at
/// `next`, the next local midnight; `None` while it has hours left.
pub(in crate::team) fn held_until(used: i64, hours: u32, next: Timestamp) -> Option<Timestamp> {
    (used >= i64::from(hours) * 3600).then_some(next)
}

impl Team {
    /// Marks each of `views` whose task runs used the team's `dailyRunHours` today: none of
    /// its runs starts before the next local midnight in `zone`. A team's day is read from the
    /// history the first time it is needed, and again after midnight.
    pub(in crate::team) async fn hold_to_budgets(
        &self,
        views: &mut HashMap<String, TeamView>,
        now: Timestamp,
        zone: &TimeZone,
    ) {
        let (start, next) = local_day(now, zone);
        for (team, view) in views.iter_mut() {
            let Some(hours) = view.policy.daily_run_hours else {
                continue;
            };
            if !self.board().budgets.knows(team, start) {
                match self.runs_since(team, start).await {
                    Some(runs) => self.board().budgets.read(team, start, runs),
                    // Tried again next pass; until then its hours do not hold it.
                    None => continue,
                }
            }
            let board = self.board();
            let used = board.budgets.used(team, start, now, &running(&board, team));
            view.budget_until = held_until(used, hours, next);
        }
    }

    /// The runs of `team`'s tasks whose history entries were written since `start`: task,
    /// start and end; `None` when the history could not be read.
    async fn runs_since(
        &self,
        team: &str,
        start: Timestamp,
    ) -> Option<Vec<(String, Timestamp, Timestamp)>> {
        let wanted = team.to_owned();
        let records = self
            .store
            .call(move |store| store.team_history_since(&wanted, "attempt", start))
            .await
            .inspect_err(|error| {
                tracing::warn!(team, code = %error.code, "could not read today's task runs");
            })
            .ok()?;
        Some(
            records
                .into_iter()
                .filter_map(|record| {
                    let entry: TeamHistoryEntry = serde_json::from_str(&record.body).ok()?;
                    let TeamHistoryEntry::Attempt(attempt) = entry else {
                        return None;
                    };
                    Some((record.job, attempt.started_at, attempt.ended_at))
                })
                .collect(),
        )
    }

    /// Notes a run of task `id` that ended, for its team's hours today.
    pub(in crate::team) fn run_ended(&self, id: &str, started: Timestamp, ended: Timestamp) {
        let mut board = self.board();
        let Some(team) = board
            .get(id)
            .and_then(|entry| entry.role().map(|(team, _)| team.to_owned()))
        else {
            return;
        };
        board.budgets.ended(&team, id, started, ended);
    }

    /// Part B3 asks before 監工 hands out `adding` tasks in `goal` (`create_tasks`, `delegate`):
    /// the refusal 監工 reads when the team's `goalMaxTasks` cannot hold them, or `None` to go
    /// on. The tasks Claude Manager hands out itself never count.
    pub(in crate::team) async fn goal_task_refusal(
        &self,
        team: &RoleTeam,
        goal: &str,
        adding: usize,
    ) -> Option<String> {
        let max = team.dispatch.goal_max_tasks?;
        if adding == 0 {
            return None;
        }
        let wanted = goal.to_owned();
        let count = match self
            .store
            .call(move |store| store.team_goal_task_count(&wanted))
            .await
        {
            Ok(count) => count,
            Err(error) => {
                tracing::warn!(goal, code = %error.code, "could not count a goal's tasks");
                return Some(
                    "Claude Manager could not count this goal's tasks against the user's limit; \
                     try again in a moment"
                        .to_owned(),
                );
            }
        };
        goal_refusal(max, count, adding)
    }
}

/// The refusal for `adding` more tasks in a goal that has `count` of the `max` allowed.
fn goal_refusal(max: u32, count: u32, adding: usize) -> Option<String> {
    let adding = u32::try_from(adding).unwrap_or(u32::MAX);
    let total = count.saturating_add(adding);
    if total <= max {
        return None;
    }
    let room = max.saturating_sub(count);
    Some(format!(
        "The user allows at most {max} tasks in this goal and it has {count}; these {adding} \
         would make {total}. You can hand out {room} more. Do the rest with fewer, larger tasks, \
         or ask the user to raise the limit in Claude Manager (the team's dispatch settings); do \
         not get around it."
    ))
}

#[cfg(test)]
#[path = "budget_tests.rs"]
mod tests;
