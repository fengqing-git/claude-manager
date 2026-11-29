//! Automatic checks (`docs/delegation.md`〈自動驗收與喚醒〉): after a run that reported, the
//! project's check command (驗收指令) runs in the task's worktree, in the worker's Linux or,
//! for an agent, on this computer. What it printed goes in the task's history as a `check`
//! entry. A failure goes back to the same worker and conversation by itself, without waking
//! the main account, until it has failed the same way as many times as the main account's
//! review policy allows; then the main account is woken ("needs you"). A pass, or no check,
//! leaves the task waiting for review, batched with other routine ones.

mod command;
pub(in crate::team) mod list;
pub(in crate::team) mod place;
mod settings;
pub(in crate::team) mod sites;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::Arc;

use cm_proto::{
    DEFAULT_CHECK_ID, TeamCheck, TeamCheckAction, TeamCheckOutcome, TeamHistoryEntry, TeamJobItem,
    TeamJobState, TeamNotificationKind, TeamSpeaker,
};
use jiff::Timestamp;
use tokio::sync::watch;
use tokio::time::Instant;

use self::command::Ran;
use self::list::{Check, TaskCheck};
use self::place::Runner;
pub(crate) use self::settings::{
    projects, review_policy, set_project, set_review_policy, set_risk,
};
use super::Team;
use super::board::Wish;
use super::runner::Ended;

/// Most of the output feedback to the worker carries, and a wake of the main account.
const FEEDBACK_OUTPUT_BYTES: usize = 4000;
const WAKE_OUTPUT_BYTES: usize = 1500;
/// Lines of the output compared to tell whether two failures are the same.
const COMPARED_LINES: usize = 30;

/// The checks that ran after a run, in order, and what follows them: the last one's action
/// (a failure stops the rest).
#[derive(Debug)]
pub(super) struct Checked {
    checks: Vec<TeamCheck>,
    /// What wakes the main account (passed, did not run, or needs you).
    wake: String,
    /// What a send-back carries: the failed check and its output.
    feedback: String,
    /// Checks of the same failure in a row before the main account is woken.
    rounds: u32,
}

impl Checked {
    fn action(&self) -> TeamCheckAction {
        self.checks
            .last()
            .map_or(TeamCheckAction::Review, |check| check.action)
    }

    /// Every check that ran passed: none failed, and none could not run.
    fn has_passed(&self) -> bool {
        self.checks
            .iter()
            .all(|check| check.outcome == TeamCheckOutcome::Passed)
    }
}

/// What a run needs to know to check its task.
struct Subject {
    leader: cm_model::InstanceId,
    /// For a task of a team: the team, whose list and policy it follows.
    team: Option<String>,
    helper: Option<cm_model::InstanceId>,
    /// The agent doing it, by name, for a task of a team done by one.
    agent: Option<String>,
    worktree: PathBuf,
    folder: String,
    /// The ids of the project's checks the task names.
    named: Vec<String>,
}

impl Team {
    /// Runs the project's checks after a run that reported; `None` when there is none to run:
    /// no check, a run that did not report, a review task, or messages that make the task go
    /// on at once. A team's task runs the checks it names, else those of its project's list
    /// marked `task`, one by one until one fails (`docs/team-dispatch.md`〈任務驗收從允許清單
    /// 挑〉); an old task its main account's single command.
    pub(super) async fn check_run(
        &self,
        id: &str,
        ended: &Ended,
        wish: &mut watch::Receiver<Wish>,
    ) -> Option<Checked> {
        if ended.state != TeamJobState::Done || ended.report.is_none() {
            return None;
        }
        // Messages that waited start the next run at once: checks wait for its report.
        if self.goes_on_with_waiting(id, ended.state) {
            return None;
        }
        let subject = self.subject(id)?;
        let planned = self.planned_checks(&subject).await;
        if planned.is_empty() {
            return None;
        }
        let rounds = self.check_rounds(&subject).await;
        let history = self.history_entries(id).await.unwrap_or_default();
        let work = match &subject.helper {
            Some(helper) => Runner::Linux(*helper),
            None => Runner::Here,
        };
        let mut checks: Vec<TeamCheck> = Vec::with_capacity(planned.len());
        for planned in planned {
            let key = subject
                .team
                .as_ref()
                .map(|_| planned_id(&planned).to_owned());
            let (command, ran, started_at, ended_at, took) = match planned {
                TaskCheck::Gone(gone) => {
                    let now = Timestamp::now();
                    let why = format!("the check {gone} is no longer in the project's list");
                    (String::new(), Ran::did_not_run(&why), now, now, 0)
                }
                TaskCheck::Run(check) => {
                    self.step(
                        id,
                        format!("Check: {}", super::stream::clean(&check.command, 120)),
                    );
                    self.flush_step(id);
                    let runner = self.runner_for(id, &subject, &check, work.clone()).await;
                    let started_at = Timestamp::now();
                    let started = Instant::now();
                    tracing::info!(job = id, check = check.id, "a task's check started");
                    let ran = self
                        .run_check_with(
                            &runner,
                            subject.worktree.clone(),
                            &check,
                            format!("team:{id}"),
                            wish,
                        )
                        .await;
                    let took = started.elapsed().as_secs();
                    (check.command, ran, started_at, Timestamp::now(), took)
                }
            };
            let earlier = failures_since_review(&history, key.as_deref());
            let (streak, action) = decide(&ran, &earlier, rounds);
            let check = TeamCheck {
                id: key,
                command,
                outcome: ran.outcome,
                exit_code: ran.exit_code,
                output: ran.output,
                streak,
                action,
                started_at,
                ended_at,
            };
            tracing::info!(
                job = id,
                check = check.id.as_deref().unwrap_or_default(),
                outcome = ?check.outcome,
                exit_code = check.exit_code,
                streak,
                action = ?action,
                seconds = took,
                "a task's check ended"
            );
            let has_failed = matches!(
                check.outcome,
                TeamCheckOutcome::Failed | TeamCheckOutcome::TimedOut
            );
            checks.push(check);
            // The first failure decides; a stopped task runs nothing more.
            if has_failed || *wish.borrow() != Wish::Run {
                break;
            }
        }
        let last = checks.last()?;
        let feedback = feedback(last, rounds);
        let wake = wake_text(&checks, ended.report.as_deref());
        Some(Checked {
            checks,
            wake,
            feedback,
            rounds,
        })
    }

    /// The checks a report runs, in order.
    async fn planned_checks(&self, subject: &Subject) -> Vec<TaskCheck> {
        match &subject.team {
            Some(team) => {
                let list = self.project_checks(team, &subject.folder).await;
                list::for_task(&list, &subject.named)
            }
            None => {
                let (leader, folder) = (subject.leader, subject.folder.clone());
                let project = self
                    .store
                    .call(move |store| store.team_project(leader, &folder))
                    .await
                    .ok()
                    .flatten();
                project
                    .and_then(|project| {
                        let command = project
                            .check_command
                            .filter(|command| !command.trim().is_empty())?;
                        Some(TaskCheck::Run(Check {
                            id: DEFAULT_CHECK_ID.to_owned(),
                            command,
                            limit: std::time::Duration::from_secs(
                                u64::from(project.check_timeout_minutes) * 60,
                            ),
                            platform: None,
                        }))
                    })
                    .into_iter()
                    .collect()
            }
        }
    }

    /// Failures of the same check in a row before the main account is woken.
    async fn check_rounds(&self, subject: &Subject) -> u32 {
        let leader = subject.leader;
        match &subject.team {
            Some(team) => crate::teams::data::review_policy(&self.store, team)
                .await
                .map_or(cm_proto::DEFAULT_CHECK_ROUNDS, |policy| policy.check_rounds),
            None => self
                .store
                .call(move |store| store.team_review_policy(leader))
                .await
                .map_or(cm_proto::DEFAULT_CHECK_ROUNDS, |policy| policy.check_rounds),
        }
        .max(1)
    }

    /// What runs `check` for a task whose work is where `work` says.
    async fn runner_for(&self, id: &str, subject: &Subject, check: &Check, work: Runner) -> Runner {
        let linux = match (check.platform, subject.helper, &subject.agent) {
            (Some(cm_proto::WorkPlatform::Linux), Some(helper), _) => Some(helper),
            // An agent's worktree is in the folder its team's git account shares.
            (Some(cm_proto::WorkPlatform::Linux), None, Some(agent)) => self
                .git_account(id, agent)
                .await
                .ok()
                .map(|(account, _)| account),
            _ => None,
        };
        place::runner(check.platform, work, linux)
    }

    /// Ends a run whose task was checked: the run's end goes untold, and then the task waits
    /// for review with the checks' word on it, or goes back to its worker. A check failing the
    /// same way `checkRounds` times counts as a rejection (`docs/team-dispatch.md`〈逐級升級〉):
    /// at level 2 the task goes to the next member instead of waking 監工.
    pub(super) async fn finish_checked(
        self: &Arc<Self>,
        id: &str,
        ended: Ended,
        mut checked: Checked,
        ran_until: super::runner::RanUntil,
    ) {
        let is_cleaned = self.board().get(id).is_some_and(|entry| entry.job.cleaned);
        if let Some(last) = checked.checks.last_mut()
            && last.action == TeamCheckAction::SentBack
            && is_cleaned
        {
            last.action = TeamCheckAction::NeedsYou;
        }
        let count = checked.checks.len();
        let notices: Vec<TeamJobItem> = checked
            .checks
            .iter()
            .enumerate()
            .map(|(index, check)| TeamJobItem::Notice {
                text: notice(check, index + 1 == count),
                is_error: check.outcome != TeamCheckOutcome::Passed,
            })
            .collect();
        self.record(id, notices);
        self.flush_live(id).await;
        let report = ended.report.clone();
        match checked.action() {
            TeamCheckAction::Review => {
                let changed = ended
                    .outcome
                    .as_ref()
                    .and_then(|outcome| outcome.changed_files);
                let route = self.route_report(id, checked.has_passed(), changed).await;
                let held = route != super::review::Route::Tell;
                if !held {
                    // Told before the state changes, like any run's end.
                    self.notify(id, TeamNotificationKind::Finished, &checked.wake)
                        .await;
                }
                let state = self
                    .finish_with(id, ended, checked.checks, ran_until, false)
                    .await;
                if held {
                    self.after_report(id, state, route, report.as_deref(), &checked.wake)
                        .await;
                }
            }
            TeamCheckAction::NeedsYou => {
                self.check_needs_you(id, ended, checked, ran_until).await;
            }
            TeamCheckAction::SentBack => {
                let feedback = std::mem::take(&mut checked.feedback);
                self.finish_with(id, ended, checked.checks, ran_until, false)
                    .await;
                self.check_sends_back(id, feedback).await;
            }
        }
    }

    /// A check failed the same way too often: 監工 is woken as before, unless the rejection
    /// it counts moves the task to another member (level 2) or fails it (level 3).
    async fn check_needs_you(
        self: &Arc<Self>,
        id: &str,
        ended: Ended,
        checked: Checked,
        ran_until: super::runner::RanUntil,
    ) {
        use super::escalation::Next;
        let planned = self.plan_rejection(id).await;
        let hands_over = planned.as_ref().is_some_and(|planned| {
            matches!(planned.next, Next::Escalate(_)) && planned.has_someone
        });
        let fails = planned
            .as_ref()
            .is_some_and(|planned| matches!(planned.next, Next::Fail(_)));
        let Checked {
            checks,
            wake,
            feedback,
            rounds,
        } = checked;
        if !hands_over && !fails {
            self.notify(id, TeamNotificationKind::Finished, &wake).await;
        }
        let state = self.finish_with(id, ended, checks, ran_until, false).await;
        if let Some(planned) = planned {
            if hands_over && state == TeamJobState::Review {
                // The next member goes on with the check's failure, without waking 監工; the
                // next routine news carries it.
                self.apply_rejection(id, planned, true).await;
                let feedback = format!(
                    "{feedback}\n\nIt failed this way {rounds} times in a row, so another \
                     member takes the task over."
                );
                self.check_sends_back(id, feedback).await;
                return;
            }
            self.apply_rejection(id, planned, false).await;
        }
        if !fails {
            // Marked once the task waits for review: a review woken while the run's end was
            // still being written would drop a mark on a task that did not wait for one yet.
            self.needs_you(id);
        }
    }

    /// The check's failure goes back to the task's member, without waking 監工.
    async fn check_sends_back(self: &Arc<Self>, id: &str, feedback: String) {
        if let Err(refusal) = self.send_back(id, feedback, TeamSpeaker::Check).await {
            let why = refusal
                .text()
                .unwrap_or_else(|| "the task is gone".to_owned());
            tracing::warn!(
                job = id,
                why,
                "a task whose check failed could not go back to its worker"
            );
            self.needs_you(id);
            self.notify(
                id,
                TeamNotificationKind::Failed,
                &format!("Its check failed and it could not go back to its worker: {why}"),
            )
            .await;
        }
    }

    fn subject(&self, id: &str) -> Option<Subject> {
        let board = self.board();
        let entry = board.get(id)?;
        if entry.job.cleaned || entry.job.worktree.is_empty() {
            return None;
        }
        let place = entry.job.place.as_ref();
        // A review task changes nothing: there is nothing of its own to check.
        if place.is_some_and(|place| place.flow.reviews.is_some()) {
            return None;
        }
        let folder = if entry.job.folder.is_empty() {
            entry.repository()?.to_str()?.to_owned()
        } else {
            entry.job.folder.clone()
        };
        let team = entry.role().map(|(team, _)| team.to_owned());
        Some(Subject {
            leader: entry.job.leader,
            agent: entry
                .job
                .agent
                .as_ref()
                .map(|_| entry.job.helper_name.clone()),
            helper: entry.job.helper,
            worktree: PathBuf::from(&entry.job.worktree),
            folder,
            named: place
                .and_then(|place| place.work.as_ref())
                .map(|work| work.checks.clone())
                .unwrap_or_default(),
            team,
        })
    }
}

fn planned_id(planned: &TaskCheck) -> &str {
    match planned {
        TaskCheck::Run(check) => &check.id,
        TaskCheck::Gone(id) => id,
    }
}

/// Failed runs of check `id` (an old task's single check: `None`) back to its last pass or the
/// last review that was not automatic, newest first. Checks from before lists count as the
/// project's `default`.
fn failures_since_review(entries: &[TeamHistoryEntry], id: Option<&str>) -> Vec<TeamCheck> {
    let id = id.unwrap_or(DEFAULT_CHECK_ID);
    let mut failures = Vec::new();
    for entry in entries.iter().rev() {
        match entry {
            TeamHistoryEntry::Check(check)
                if check.id.as_deref().unwrap_or(DEFAULT_CHECK_ID) == id =>
            {
                match check.outcome {
                    TeamCheckOutcome::Passed => break,
                    TeamCheckOutcome::DidNotRun => {}
                    TeamCheckOutcome::Failed | TeamCheckOutcome::TimedOut => {
                        failures.push(check.clone());
                    }
                }
            }
            TeamHistoryEntry::Review(review) if review.by != TeamSpeaker::Check => break,
            TeamHistoryEntry::Reassigned(_) => break,
            _ => {}
        }
    }
    failures
}

/// How many times in a row it failed the same way, and what follows.
fn decide(ran: &Ran, earlier: &[TeamCheck], rounds: u32) -> (u32, TeamCheckAction) {
    match ran.outcome {
        TeamCheckOutcome::Passed => (0, TeamCheckAction::Review),
        // Nothing was learned of the work: the main account sees it as it is.
        TeamCheckOutcome::DidNotRun => (0, TeamCheckAction::Review),
        TeamCheckOutcome::Failed | TeamCheckOutcome::TimedOut => {
            let streak = match earlier.first() {
                Some(last) if is_same(last, ran) => last.streak.saturating_add(1),
                _ => 1,
            };
            let total = u32::try_from(earlier.len())
                .unwrap_or(u32::MAX)
                .saturating_add(1);
            // Failing in new ways is progress, but not without end.
            if streak >= rounds || total >= rounds.saturating_mul(2) {
                (streak, TeamCheckAction::NeedsYou)
            } else {
                (streak, TeamCheckAction::SentBack)
            }
        }
    }
}

/// The same outcome and exit code, and the same last lines once numbers are left out (times,
/// counts and addresses change between runs of the same failure).
fn is_same(earlier: &TeamCheck, ran: &Ran) -> bool {
    earlier.outcome == ran.outcome
        && earlier.exit_code == ran.exit_code
        && shape(&earlier.output) == shape(&ran.output)
}

fn shape(output: &str) -> Vec<String> {
    let lines: Vec<String> = output
        .lines()
        .map(|line| {
            line.chars()
                .filter(|character| !character.is_ascii_digit() && !character.is_whitespace())
                .collect::<String>()
        })
        .filter(|line| !line.is_empty())
        .collect();
    let skip = lines.len().saturating_sub(COMPARED_LINES);
    lines.into_iter().skip(skip).collect()
}

fn how_it_ended(check: &TeamCheck) -> String {
    match (check.outcome, check.exit_code) {
        (TeamCheckOutcome::TimedOut, _) => "it ran out of time".to_owned(),
        (_, Some(code)) => format!("exit code {code}"),
        (_, None) => "no exit code".to_owned(),
    }
}

/// How a check is named to Claude: an old task's by its command, one of the project's list by
/// its id and command.
fn named(check: &TeamCheck) -> String {
    match &check.id {
        Some(id) if check.command.is_empty() => format!("`{id}`"),
        Some(id) => format!("{id} (`{}`)", check.command),
        None => format!("`{}`", check.command),
    }
}

/// What the worker gets back: the command, how it ended and the end of its output.
fn feedback(check: &TeamCheck, rounds: u32) -> String {
    let output = command::tail(&check.output, FEEDBACK_OUTPUT_BYTES);
    let which = match &check.id {
        Some(id) => format!("the project's check {id}"),
        None => "the project's check".to_owned(),
    };
    format!(
        "Claude Manager ran {which} in your worktree after your report, and it failed \
         ({ending}). Fix the cause, run the check yourself until it passes, commit, and report \
         again. After {rounds} failures in a row the same way, the main account is asked \
         instead.\n\n$ {command}\n\n```\n{output}\n```",
        ending = how_it_ended(check),
        command = check.command,
        output = output.replace("```", "'''"),
    )
}

/// What the main account hears with the task's report: the check that needs it, or what
/// passed and what did not run.
fn wake_text(checks: &[TeamCheck], report: Option<&str>) -> String {
    let summary = report.map(super::report::summary).unwrap_or_default();
    let head = match checks.last() {
        Some(check) if check.action == TeamCheckAction::NeedsYou => format!(
            "Its check {name} failed {streak} times in a row ({ending}); it was not sent back \
             again and needs you. The check's last lines:\n{output}",
            name = named(check),
            streak = check.streak,
            ending = how_it_ended(check),
            output = command::tail(&check.output, WAKE_OUTPUT_BYTES),
        ),
        _ => {
            let passed: Vec<String> = checks
                .iter()
                .filter(|check| check.outcome == TeamCheckOutcome::Passed)
                .map(named)
                .collect();
            let mut said = Vec::new();
            match passed.as_slice() {
                [] => {}
                [one] => said.push(format!("Its check {one} passed.")),
                many => said.push(format!("Its checks {} passed.", many.join(", "))),
            }
            for check in checks
                .iter()
                .filter(|check| check.outcome == TeamCheckOutcome::DidNotRun)
            {
                said.push(format!(
                    "Its check {} did not run: {}.",
                    named(check),
                    command::tail(&check.output, 300)
                ));
            }
            said.join(" ")
        }
    };
    if summary.is_empty() {
        head
    } else {
        format!("{head}\n\nIts report begins:\n{summary}")
    }
}

/// The line the task's live transcript gets; only the last check says what follows.
fn notice(check: &TeamCheck, is_last: bool) -> String {
    let took = check
        .ended_at
        .duration_since(check.started_at)
        .as_secs()
        .max(0);
    let ending = match check.outcome {
        TeamCheckOutcome::Passed => "passed".to_owned(),
        TeamCheckOutcome::DidNotRun => "did not run".to_owned(),
        TeamCheckOutcome::Failed | TeamCheckOutcome::TimedOut => {
            format!("failed ({})", how_it_ended(check))
        }
    };
    let next = match (is_last, check.action) {
        (false, _) => "the next check runs",
        (true, TeamCheckAction::Review) => "it waits for review",
        (true, TeamCheckAction::SentBack) => "it goes back to its worker",
        (true, TeamCheckAction::NeedsYou) => "the main account is asked",
    };
    format!("Check {} {ending} after {took}s; {next}.", named(check))
}

/// A `check` history entry as the `history` tool shows it: the end of the output only.
pub(super) fn shown(check: &TeamCheck) -> serde_json::Value {
    serde_json::json!({
        "kind": "check",
        "id": check.id,
        "command": check.command,
        "outcome": match check.outcome {
            TeamCheckOutcome::Passed => "passed",
            TeamCheckOutcome::Failed => "failed",
            TeamCheckOutcome::TimedOut => "timed_out",
            TeamCheckOutcome::DidNotRun => "did_not_run",
        },
        "exitCode": check.exit_code,
        "streak": check.streak,
        "action": match check.action {
            TeamCheckAction::Review => "review",
            TeamCheckAction::SentBack => "sent_back",
            TeamCheckAction::NeedsYou => "needs_you",
        },
        "output": command::tail(&check.output, WAKE_OUTPUT_BYTES),
        "at": check.ended_at.to_string(),
    })
}
