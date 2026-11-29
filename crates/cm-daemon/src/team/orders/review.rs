//! Reviewing what a worker handed back: accept it (已完成), send it back to the same worker
//! and conversation with feedback (需修改), or free a waiting task from a worker it cannot go
//! on with. Every review is kept in the task's history.

use std::sync::Arc;

use cm_proto::{
    MAX_REVIEW_BYTES, TeamAttemptCause, TeamEligibility, TeamHistoryEntry, TeamJob, TeamJobState,
    TeamMemberRef, TeamReassigned, TeamReview, TeamSpeaker, TeamVerdict, TeamWorker,
};
use jiff::Timestamp;

use super::super::Team;
use super::super::board::{Entry, is_active};
use super::super::jobs::{Refusal, head_of, refused, refused_for};
use super::super::scheduler::plan::WorkerKey;
use super::checks::check_eligibility;
use super::is_waiting;

/// How many earlier commits the feedback message lists.
const LISTED_COMMITS: usize = 10;

/// The tasks whose merge was asked for, for tests of the hook part A2 implements.
#[cfg(test)]
static MERGES_ASKED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

#[cfg(test)]
pub(in crate::team) fn merges_asked() -> Vec<String> {
    MERGES_ASKED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

impl Team {
    /// Accepts a task: its work is done (`done`). Tasks waiting on it may start.
    pub(in crate::team) async fn accept(
        self: &Arc<Self>,
        id: &str,
        note: Option<String>,
        by: TeamSpeaker,
    ) -> Result<TeamJob, Refusal> {
        let note = note
            .map(|note| text(&note, "note", true))
            .transpose()
            .map_err(Refusal::NotNow)?
            .unwrap_or_default();
        let review = {
            let mut board = self.board();
            let entry = board.get_mut(id).ok_or(Refusal::Unknown)?;
            match entry.job.state {
                TeamJobState::Review
                | TeamJobState::Paused
                | TeamJobState::Failed
                | TeamJobState::ChangesRequested => {}
                TeamJobState::Queued => {
                    return Err(refused(
                        "the task has not been worked on yet; cancel it if it is not needed",
                    ));
                }
                TeamJobState::Done => return Err(refused("the task is accepted already")),
                TeamJobState::Cancelled => return Err(refused("the task was cancelled")),
                _ => {
                    return Err(refused(
                        "the task is still running; wait for its report, or pause it first",
                    ));
                }
            }
            let review = TeamReview {
                round: entry.job.round.saturating_add(1),
                by,
                verdict: TeamVerdict::Accepted,
                text: note,
                commit: head(entry),
                at: Timestamp::now(),
            };
            entry.job.state = TeamJobState::Done;
            entry.job.waiting = None;
            entry.job.step = None;
            entry.pending = None;
            review
        };
        self.add_history(id, TeamHistoryEntry::Review(review)).await;
        // Its member's turn counts towards its record before anyone hears it was accepted (the
        // app reads the records again then), and before its escalation clears below.
        self.credit_outcome(id, super::super::outcomes::Credit::Accepted)
            .await;
        let job = self
            .change(id, true, |_| {})
            .await
            .ok_or(Refusal::Unknown)?;
        // The main account has seen how it stands.
        self.learned(id).await;
        self.add_job_activity(id, cm_proto::TeamActivityWhat::Accepted)
            .await;
        tracing::info!(job = id, "a task was accepted");
        // Accepted: an open cross review stops, its rejections start over, and its goal merges
        // it (`docs/team-dispatch.md`〈逐級升級〉〈佇列〉).
        self.drop_open_review(id).await;
        self.clear_escalation(id, false).await;
        self.enqueue_merge(id).await;
        #[cfg(test)]
        MERGES_ASKED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(id.to_owned());
        let job = self.job(id).unwrap_or(job);
        match super::super::roles::place::role_of(&job) {
            Some((team, _)) => self.prune_team(team).await,
            None => self.prune(job.leader).await,
        }
        self.kick();
        Ok(job)
    }

    /// Sends a task back with feedback: it goes to the same worker and continues the same
    /// conversation, ahead of new tasks of its priority. Without a conversation to continue it
    /// starts over with the task, the feedback and the earlier report.
    pub(in crate::team) async fn send_back(
        self: &Arc<Self>,
        id: &str,
        feedback: String,
        by: TeamSpeaker,
    ) -> Result<TeamJob, Refusal> {
        let feedback = text(&feedback, "feedback", false).map_err(Refusal::NotNow)?;
        let earlier = self.report_of(id).await;
        let review = {
            let mut board = self.board();
            let entry = board.get(id).ok_or(Refusal::Unknown)?;
            match entry.job.state {
                TeamJobState::Review
                | TeamJobState::Done
                | TeamJobState::Paused
                | TeamJobState::Failed => {}
                TeamJobState::Cancelled => return Err(refused("the task was cancelled")),
                TeamJobState::Queued | TeamJobState::ChangesRequested => {
                    return Err(refused(
                        "the task is waiting for its worker already; message_task adds to what it gets",
                    ));
                }
                _ => {
                    return Err(refused(
                        "the task is still running; message it, or wait for its report",
                    ));
                }
            }
            if entry.job.cleaned {
                return Err(refused(
                    "the task's worktree was removed, so it cannot go on; hand it out again",
                ));
            }
            if entry.is_cleaning {
                return Err(refused(super::super::clean::CLEANING));
            }
            let queue = super::super::roles::place::QueueKey::of(&entry.job);
            let head_rank = head_of(&board, &queue, entry.job.priority);
            let entry = board.get_mut(id).ok_or(Refusal::Unknown)?;
            let round = entry.job.round.saturating_add(1);
            let commit = head(entry);
            let message = fix_message(entry, round, &feedback, commit.as_deref(), by);
            let message = if entry.can_continue() {
                message
            } else {
                // No conversation: the next worker reads what came before.
                match &earlier {
                    Some(report) => {
                        format!("{message}\n\n## The earlier report\n\n{report}")
                    }
                    None => message,
                }
            };
            entry.pending = Some(match entry.pending.take() {
                Some(pending) => format!("{pending}\n\n{message}"),
                None => message,
            });
            if !entry.can_continue() && !entry.job.branch.is_empty() {
                // It starts over in a new branch from where this one got to.
                entry.order.base_ref = Some(entry.job.branch.clone());
            }
            entry.job.round = round;
            entry.job.state = TeamJobState::ChangesRequested;
            entry.job.rank = head_rank;
            entry.job.waiting = None;
            entry.note = None;
            TeamReview {
                round,
                by,
                verdict: TeamVerdict::SentBack,
                text: feedback,
                commit,
                at: Timestamp::now(),
            }
        };
        let job = self
            .change(id, true, |_| {})
            .await
            .ok_or(Refusal::Unknown)?;
        self.add_history(id, TeamHistoryEntry::Review(review)).await;
        self.learned(id).await;
        self.add_job_activity(id, cm_proto::TeamActivityWhat::SentBack)
            .await;
        tracing::info!(job = id, round = job.round, "a task was sent back");
        // Sent back by someone else while another engine reviews it: that review is moot.
        if by != TeamSpeaker::Reviewer {
            self.drop_open_review(id).await;
        }
        // Counted towards escalation: 監工's, the person's and a cross review's, and an
        // integration task Claude Manager's own checks sent back; a check's ordinary send-back
        // is not.
        let is_counted = match by {
            TeamSpeaker::Leader | TeamSpeaker::User | TeamSpeaker::Reviewer => true,
            TeamSpeaker::Check => job
                .place
                .as_ref()
                .is_some_and(|place| place.flow.integrates.is_some()),
            TeamSpeaker::Helper => false,
        };
        if is_counted {
            self.reject(id).await;
        }
        self.schedule().await;
        Ok(self.job(id).unwrap_or(job))
    }

    /// Lets a task go on with someone else: the next free worker it fits other than the one
    /// on it (that one only when no one else fits), its eligibility widened when it named only
    /// that worker. The work stays where it is: the same worktree and branch, and from one
    /// account to another the same conversation, which the accounts share; without it the
    /// next worker gets a brief (`handover`).
    #[cfg(test)]
    pub(in crate::team) async fn reassign(
        self: &Arc<Self>,
        id: &str,
        eligibility: Option<TeamEligibility>,
        by: TeamSpeaker,
    ) -> Result<TeamJob, Refusal> {
        self.reassign_to(id, eligibility, None, by).await
    }

    /// The same, and for a task of a team, `to`: the member of its role to take it next. `to`
    /// may be the member it has, to bring back a task that left it or waits for others. It must
    /// run the engine the task asks for; for 監工 also build for its platform, while a task the
    /// person hands over becomes theirs to place (`step: owner`).
    pub(in crate::team) async fn reassign_to(
        self: &Arc<Self>,
        id: &str,
        eligibility: Option<TeamEligibility>,
        to: Option<TeamMemberRef>,
        by: TeamSpeaker,
    ) -> Result<TeamJob, Refusal> {
        let (leader, place, state) = self
            .board()
            .get(id)
            .map(|entry| {
                let place = entry
                    .role()
                    .map(|(team, role)| (team.to_owned(), role.to_owned()));
                (entry.job.leader, place, entry.job.state)
            })
            .ok_or(Refusal::Unknown)?;
        // Said before anything about the member: whoever it is, the task cannot move now.
        may_move(state)?;
        if eligibility.is_some() && to.is_some() {
            return Err(refused_for(
                "eligibility_and_to",
                "give eligibility or to, not both",
            ));
        }
        let members = match &place {
            Some((team, role)) => Some(self.role_members(team, role).await?),
            None => None,
        };
        let to = match (to, &members) {
            (None, _) => None,
            (Some(_), None) => {
                return Err(refused_for(
                    "not_a_team_task",
                    "only a task of a team goes to a named member",
                ));
            }
            (Some(to), Some(members)) => {
                let Some(member) = members.iter().find(|member| member.worker == to) else {
                    return Err(refused_for(
                        "not_in_role",
                        "that worker is not a member of the task's role",
                    ));
                };
                if let Some((team, role)) = &place {
                    self.may_take_now(team, role, member)
                        .await
                        .map_err(|why| refused_for(why.reason, &why.text))?;
                }
                // The engine the task asks for holds for anyone. Its platform holds for 監工,
                // as for `delegate`; the person decides that one (the task is theirs to place).
                if by == TeamSpeaker::User {
                    self.check_engine(id, &member.worker, &member.name).await?;
                } else if let Some((reason, text)) =
                    self.unfit_member(id, &member.worker, &member.name).await
                {
                    return Err(refused_for(reason, &text));
                }
                Some(to)
            }
        };
        if let Some(eligibility) = &eligibility {
            let (helpers, agents) = match &members {
                Some(members) => split(members),
                None => {
                    let settings = self.settings(leader).await.map_err(Refusal::NotNow)?;
                    (settings.helpers, settings.agents)
                }
            };
            check_eligibility(eligibility, &helpers, &agents).map_err(Refusal::NotNow)?;
        }
        // Handed to a member of its role by name: placed there as named, for that member
        // (`docs/team-dispatch.md`〈第 1 階段實作備註〉).
        let named = to.as_ref().and_then(|to| {
            let member = members
                .as_ref()?
                .iter()
                .find(|member| member.worker == *to)?;
            Some(cm_proto::TeamMemberName {
                worker: to.clone(),
                name: member.name.clone(),
            })
        });
        let reassigned = 'moved: {
            let mut board = self.board();
            if named.is_some() {
                board.forget_waits(id);
            }
            let entry = board.get_mut(id).ok_or(Refusal::Unknown)?;
            let state = entry.job.state;
            may_move(state)?;
            if let Some(named) = &named
                && let Some((_, role)) = entry.role()
            {
                let role = role.to_owned();
                super::queue::named_to(entry, role, None);
                if let Some(placement) = entry
                    .job
                    .place
                    .as_mut()
                    .and_then(|place| place.placement.as_mut())
                {
                    placement.worker = Some(named.clone());
                    // Handed by the person: placed by them, so Claude Manager never moves it
                    // on its own (`docs/team-dispatch.md`〈平台〉).
                    if by == TeamSpeaker::User {
                        placement.step = cm_proto::TeamFallbackStep::Owner;
                    }
                }
            }
            let left = super::super::finish::worker_key(entry);
            let eligibility = match &to {
                Some(to) => {
                    let to = WorkerKey::from(to);
                    // Its own choice now, even after its runs failed on this task or it was
                    // moved off it before.
                    entry.failed_members.remove(&to);
                    if entry.avoid.as_ref() == Some(&to) {
                        entry.avoid = None;
                        entry.avoid_cause = None;
                    }
                    // Back to the member it had: it goes on with it, in its own conversation,
                    // rather than waiting for one it was moved off to.
                    if left.as_ref() == Some(&to) {
                        entry.job.eligibility = pinned(&to);
                        entry.note = None;
                        if !is_waiting(state) {
                            entry.job.state = TeamJobState::Queued;
                        }
                        break 'moved None;
                    }
                    Some(pinned(&to))
                }
                None => eligibility,
            };
            let Some(left) = left else {
                // Never given anyone: only who may take it changes.
                if to.is_none() {
                    return Err(refused("the task has not been given to anyone yet"));
                }
                if let Some(eligibility) = eligibility {
                    entry.job.eligibility = eligibility;
                }
                break 'moved None;
            };
            let from = TeamWorker {
                helper: entry.job.helper,
                agent: entry.job.agent.clone(),
                name: entry.job.helper_name.clone(),
            };
            // An account's conversation goes on with the next account; an agent's does not.
            let context_lost =
                entry.session.is_none() || entry.job.cleaned || entry.job.agent.is_some();
            entry.avoid = Some(left);
            entry.job.helper = None;
            entry.job.agent = None;
            entry.note = None;
            entry.run_cause = (TeamAttemptCause::Task, None);
            entry.run_by = None;
            if let Some(eligibility) = eligibility {
                entry.job.eligibility = eligibility;
            }
            if !is_waiting(state) {
                entry.job.state = TeamJobState::Queued;
            }
            Some(TeamReassigned {
                by,
                from,
                context_lost,
                cause: None,
                to: None,
                at: Timestamp::now(),
            })
        };
        let job = self
            .change(id, true, |_| {})
            .await
            .ok_or(Refusal::Unknown)?;
        if named.is_some()
            && let Some((team, _)) = &place
        {
            self.keep_dispatch(id).await;
            self.settle_task(team, id).await;
        }
        // Moved to a member by hand: its rejections count afresh, at its level.
        if named.is_some() {
            self.reset_rejections(id).await;
        }
        if let Some(reassigned) = reassigned {
            self.add_history(id, TeamHistoryEntry::Reassigned(reassigned))
                .await;
            tracing::info!(job = id, "a task left its worker");
        }
        self.schedule().await;
        Ok(self.job(id).unwrap_or(job))
    }

    /// The members of `role` in `team` as the team has them now.
    async fn role_members(
        &self,
        team: &str,
        role: &str,
    ) -> Result<Vec<cm_proto::TeamMember>, Refusal> {
        let found = self
            .role_team(team)
            .await
            .ok_or_else(|| refused_for("team_deleted", "the task's team was deleted"))?;
        found
            .roles
            .into_iter()
            .find(|found| found.id == role)
            .map(|found| found.members)
            .ok_or_else(|| refused_for("role_removed", "the task's role was removed from its team"))
    }

    /// The worker's last full report, if one was kept.
    async fn report_of(&self, id: &str) -> Option<String> {
        self.report(id)
            .await
            .map(|text| super::super::report::returned(&text))
    }
}

/// The accounts and the agents among `members`, for eligibility.
fn split(members: &[cm_proto::TeamMember]) -> (Vec<cm_model::InstanceId>, Vec<String>) {
    let mut accounts = Vec::new();
    let mut agents = Vec::new();
    for member in members {
        match &member.worker {
            TeamMemberRef::Account(account) => accounts.push(*account),
            TeamMemberRef::Agent(agent) => agents.push(agent.clone()),
        }
    }
    (accounts, agents)
}

/// Eligibility naming only `worker`.
fn pinned(worker: &WorkerKey) -> TeamEligibility {
    match worker {
        WorkerKey::Account(account) => TeamEligibility {
            accounts: vec![*account],
            ..TeamEligibility::default()
        },
        WorkerKey::Agent(agent) => TeamEligibility {
            agents: vec![agent.clone()],
            ..TeamEligibility::default()
        },
    }
}

/// Review text: some words (a note may be empty), at most 16 KiB.
fn text(words: &str, what: &str, may_be_empty: bool) -> Result<String, String> {
    if !may_be_empty && words.trim().is_empty() {
        return Err(format!("{what} is empty"));
    }
    if words.len() > MAX_REVIEW_BYTES {
        return Err(format!("{what} is longer than 16 KiB"));
    }
    if words.contains('\0') {
        return Err(format!("{what} contains a NUL character"));
    }
    Ok(words.trim().to_owned())
}

/// The branch's commit when its last run ended, as far as it was read.
fn head(entry: &Entry) -> Option<String> {
    entry
        .outcome
        .as_ref()
        .and_then(|outcome| outcome.commits.last())
        .and_then(|line| line.split_whitespace().next())
        .map(str::to_owned)
}

/// What the worker reads when its task comes back: the reviewer's points quoted, and the
/// commits they looked at.
pub(in crate::team) fn fix_message(
    entry: &Entry,
    round: u32,
    feedback: &str,
    commit: Option<&str>,
    by: TeamSpeaker,
) -> String {
    let branch = &entry.job.branch;
    let at = commit.map_or_else(String::new, |commit| format!(" at {commit}"));
    let is_check = by == TeamSpeaker::Check;
    let mut message = if is_check {
        format!(
            "{CHECK_FAILED} - round {round}]\n\n\
             Nobody reviewed it yet: the project's own check ran on {branch}{at} and failed. \
             Fix it in the same worktree and branch, commit, and report again.\n"
        )
    } else {
        format!(
            "{CHANGES_REQUESTED} - review {round}]\n\n\
             The main account reviewed your work on {branch}{at} and sends it back. Fix every \
             point below in the same worktree and branch, commit, and end with a report that \
             answers each point in order.\n"
        )
    };
    let commits: Vec<&String> = entry
        .outcome
        .as_ref()
        .map(|outcome| outcome.commits.iter().rev().take(LISTED_COMMITS).collect())
        .unwrap_or_default();
    if !commits.is_empty() {
        message.push_str("\nYour commits so far (newest first):\n");
        for commit in commits {
            message.push_str("- ");
            message.push_str(commit);
            message.push('\n');
        }
    }
    if is_check {
        // The check's own words, with its output in a block: quoting would mangle it.
        message.push('\n');
        message.push_str(feedback);
        message.push('\n');
        return message;
    }
    message.push_str("\nFeedback:\n");
    for line in feedback.lines() {
        message.push_str("> ");
        message.push_str(line);
        message.push('\n');
    }
    message
}

/// What a message of review feedback from the main account or the user starts with.
pub(in crate::team) const CHANGES_REQUESTED: &str = "[Changes requested by the main account";
/// What a message starts with when the project's check sent the work back.
pub(in crate::team) const CHECK_FAILED: &str = "[The automatic check failed";

/// Whether a task in `state` may go to someone else (`team.reassign`): not while it runs, nor
/// once it reported or finished; it waits, paused or failed.
pub(in crate::team) fn may_move(state: TeamJobState) -> Result<(), Refusal> {
    if is_active(state) {
        return Err(refused_for(
            "task_running",
            "the task is running; pause or cancel it first",
        ));
    }
    if is_waiting(state) || matches!(state, TeamJobState::Paused | TeamJobState::Failed) {
        return Ok(());
    }
    Err(refused_for(
        "task_not_movable",
        "only a task that waits, paused or failed can go to someone else",
    ))
}

#[cfg(test)]
#[path = "reassign_tests.rs"]
mod reassign_tests;
