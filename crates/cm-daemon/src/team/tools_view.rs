//! Tasks as the main account's Claude reads them: short English rows and snapshots, ids such
//! as `T-0042`, and the account's own tasks found by either of their ids.

#[path = "tools_placement.rs"]
mod placement;

use std::cmp::Reverse;
use std::collections::HashMap;
use std::path::Path;

use cm_model::Language;
use cm_proto::{
    TeamJob, TeamJobState, TeamPriority, TeamQuestion, TeamQuestionTo, TeamWaitReason, TeamWaiting,
};
use serde_json::{Value, json};

use crate::team::delegate::Caller;
use crate::team::folders::shown;
use crate::team::roles::duty;
use crate::team::roles::place::role_of;
use crate::team::{Team, board};
use crate::team::{orders, report, stream};
pub(in crate::team) use placement::{kind_word, placement_reason};

/// Each state by the name the tools use, the daemon's own.
pub(super) const STATES: [(TeamJobState, &str); 11] = [
    (TeamJobState::Queued, "queued"),
    (TeamJobState::Starting, "starting"),
    (TeamJobState::Working, "working"),
    (TeamJobState::Pausing, "pausing"),
    (TeamJobState::Paused, "paused"),
    (TeamJobState::Review, "review"),
    (TeamJobState::ChangesRequested, "changes_requested"),
    (TeamJobState::WaitingAnswer, "waiting_answer"),
    (TeamJobState::Done, "done"),
    (TeamJobState::Failed, "failed"),
    (TeamJobState::Cancelled, "cancelled"),
];

pub(in crate::team) fn state(state: TeamJobState) -> &'static str {
    board::state_name(state)
}

pub(in crate::team) fn priority(priority: TeamPriority) -> &'static str {
    orders::priority_name(priority)
}

/// `T-0042`; tasks from before work orders have no number and keep their short id.
pub(in crate::team) fn shown_id(job: &TeamJob) -> String {
    if job.number > 0 {
        orders::label(job.number)
    } else {
        job.id.clone()
    }
}

/// The caller's tasks by short id, as the tools call them, with their titles, and its team's
/// roles by id.
#[derive(Default)]
pub(in crate::team) struct Names {
    tasks: HashMap<String, String>,
    titles: HashMap<String, String>,
    roles: HashMap<String, String>,
}

impl Names {
    pub(in crate::team) async fn of(team: &Team, caller: &Caller) -> Self {
        let roles = match caller.team() {
            Some(id) => team
                .role_team(id)
                .await
                .map(|found| {
                    found
                        .roles
                        .iter()
                        .map(|role| (role.id.clone(), duty::role_name(role)))
                        .collect()
                })
                .unwrap_or_default(),
            None => HashMap::new(),
        };
        let (tasks, titles) = team
            .board()
            .entries()
            .filter(|entry| caller.queue.holds(&entry.job))
            .map(|entry| {
                (
                    (entry.job.id.clone(), shown_id(&entry.job)),
                    (entry.job.id.clone(), entry.job.title.clone()),
                )
            })
            .unzip();
        Self {
            tasks,
            titles,
            roles,
        }
    }

    /// A task's title, as people know it (they never see its number).
    pub(in crate::team) fn title(&self, id: &str) -> Option<&str> {
        self.titles.get(id).map(String::as_str)
    }

    pub(in crate::team) fn get(&self, id: &str) -> String {
        self.tasks.get(id).cloned().unwrap_or_else(|| id.to_owned())
    }

    fn all(&self, ids: &[String]) -> Vec<String> {
        ids.iter().map(|id| self.get(id)).collect()
    }

    /// A role's name; its id when the team no longer has it.
    pub(in crate::team) fn role(&self, id: &str) -> String {
        self.roles.get(id).cloned().unwrap_or_else(|| id.to_owned())
    }
}

/// The short id of one of the caller's tasks, named by id or number; tasks of other queues
/// (another main account's, a team's, or another team's) do not exist for it.
pub(in crate::team) fn find(team: &Team, caller: &Caller, name: &str) -> Result<String, String> {
    team.board().resolve(&caller.queue, name).ok_or_else(|| {
        format!(
            "there is no task {} {}",
            stream::clean(name, 20),
            if caller.team().is_some() {
                "in this team"
            } else {
                "for this account"
            }
        )
    })
}

/// Who works on a task of a team, its role, its checklist and how often it changed hands.
fn add_place(shown: &mut Value, job: &TeamJob, names: &Names) {
    let Some((_, role)) = role_of(job) else {
        if !job.helper_name.is_empty() {
            shown["helper"] = json!(job.helper_name);
        }
        return;
    };
    shown["role"] = json!(names.role(role));
    if !job.helper_name.is_empty() {
        shown["member"] = json!(job.helper_name);
    }
    let Some(place) = &job.place else {
        return;
    };
    if let Some(progress) = &place.progress {
        shown["progress"] = json!(format!("{}/{}", progress.done, progress.total));
    }
    if place.handovers > 0 {
        shown["handovers"] = json!(place.handovers);
    }
    let kind = place.work.as_ref().and_then(|work| work.kind).or_else(|| {
        place
            .placement
            .as_ref()
            .and_then(|placement| placement.kind)
    });
    if let Some(kind) = kind {
        shown["kind"] = json!(kind_word(kind));
    }
    if let Some(placement) = &place.placement {
        shown["placement"] = json!({
            "step": crate::teams::convert::word(&placement.step),
            "reason": placement_reason(placement, names),
        });
    }
    if let Some(milestone) = place.work.as_ref().and_then(|work| work.milestone.as_ref()) {
        shown["milestone"] = json!(milestone);
    }
    add_flow(shown, &place.flow, names);
}

/// Phase 2 of a task (`docs/team-dispatch.md`〈第 2 階段〉): its cross review, escalation level,
/// merge, and what it reviews or integrates.
fn add_flow(shown: &mut Value, flow: &cm_proto::TeamJobFlow, names: &Names) {
    use crate::teams::convert::word;
    if let Some(review) = &flow.review {
        let mut told = json!({
            "reviewer": review.reviewer.name,
            "round": review.round,
        });
        if let Some(verdict) = &review.verdict {
            told["verdict"] = json!(word(verdict));
        }
        if review.job.is_some() {
            told["isOpen"] = json!(true);
        }
        if review.same_engine {
            told["sameEngine"] = json!(true);
        }
        shown["crossReview"] = told;
    }
    if let Some(escalation) = flow
        .escalation
        .as_ref()
        .filter(|escalation| escalation.level > 1)
    {
        shown["escalationLevel"] = json!(escalation.level);
    }
    if let Some(merge) = &flow.merge {
        shown["merge"] = json!(word(&merge.state));
    }
    if let Some(reviews) = &flow.reviews {
        shown["reviews"] = json!(names.get(&reviews.job));
    }
    if let Some(integrates) = &flow.integrates {
        shown["integrates"] = json!(names.get(&integrates.job));
    }
}

/// Why a waiting task has not started, in a few words.
pub(in crate::team) fn wait_reason(waiting: &TeamWaiting, names: &Names) -> String {
    match waiting.reason {
        TeamWaitReason::Dependencies => format!(
            "waits for {} to be accepted",
            names.all(&waiting.jobs).join(", ")
        ),
        TeamWaitReason::DependencyDropped => format!(
            "cannot start: {} will not be accepted as it stands (cancelled, failed or \
             deleted); accept or retry it, or remove it from depends_on",
            names.all(&waiting.jobs).join(", ")
        ),
        TeamWaitReason::FactoryPaused => "the factory is paused".into(),
        TeamWaitReason::WorkersBusy if waiting.jobs.is_empty() => {
            "every eligible helper is busy".into()
        }
        TeamWaitReason::WorkersBusy => format!(
            "{} pauses at the end of its step to make room for it",
            names.all(&waiting.jobs).join(", ")
        ),
        TeamWaitReason::NoEligibleWorker => {
            "no helper this account lists fits its eligibility".into()
        }
        TeamWaitReason::WorkerUnavailable => {
            "its helper cannot take it now (reassign moves it to another)".into()
        }
        TeamWaitReason::RateLimited => "too many tasks started this minute".into(),
        TeamWaitReason::RoleEmpty => match waiting.until {
            Some(until) => format!(
                "its role has no member who can take it; Claude Manager routes it to another \
                 role at {until} unless the user adds one"
            ),
            None => "its role has no member who can take it; Claude Manager routes it to \
                     another role soon"
                .into(),
        },
        TeamWaitReason::NeedsOwner => "no member can take it; it waits for the user to act on \
             its suggestion card in Claude Manager (do not hand it out again)"
            .into(),
        TeamWaitReason::TeamFull => "the team runs as many tasks at once as the user allows".into(),
        TeamWaitReason::AreaLocked => format!(
            "{} changes the same areas; it starts once that is merged",
            names.all(&waiting.jobs).join(", ")
        ),
        TeamWaitReason::BudgetReached => match waiting.until {
            Some(until) => format!(
                "the team used the hours of task runs the user allows today; it starts at \
                 {until} unless the user raises the limit"
            ),
            None => "the team used the hours of task runs the user allows today".into(),
        },
        TeamWaitReason::OpenFilesLimit => format!(
            "this Mac is close to its limit of open files, so agents on it start nothing new; \
             it starts by itself once fewer than {}% are in use",
            crate::open_files::RELEASE_PERCENT
        ),
        TeamWaitReason::WorkerResting
            if waiting.rest == Some(cm_proto::TeamRestReason::SignInEnded) =>
        {
            "no eligible helper can take it now: Claude Code there was signed out (its sign-in \
             ended); it starts by itself once the user signs in there again (helpers says which)"
                .into()
        }
        TeamWaitReason::WorkerResting if waiting.rest == Some(cm_proto::TeamRestReason::Held) => {
            let name = waiting
                .worker
                .as_ref()
                .map_or("its member", |worker| worker.name.as_str());
            format!(
                "no member of its role can take it now: the user paused {name}; it waits, and \
                 starts by itself once the user resumes {name} or adds a member to the role"
            )
        }
        TeamWaitReason::WorkerResting
            if waiting.rest == Some(cm_proto::TeamRestReason::MemoryLow) =>
        {
            "no eligible helper can take it now: its Linux has too little memory left for \
             another session; it starts by itself once some frees up (helpers says how much)"
                .into()
        }
        TeamWaitReason::WorkerResting
            if waiting.rest == Some(cm_proto::TeamRestReason::ConnectionsFull) =>
        {
            "no eligible helper can take it now: its conversations hold too many MCP connections \
             for another session to get its tools; it starts by itself once some close"
                .into()
        }
        TeamWaitReason::WorkerResting => {
            let why = match (waiting.rest, waiting.window) {
                (
                    Some(cm_proto::TeamRestReason::Quota),
                    Some(cm_proto::TeamQuotaWindow::FiveHour),
                ) => "out of or close to its 5-hour usage",
                (
                    Some(cm_proto::TeamRestReason::Quota),
                    Some(cm_proto::TeamQuotaWindow::Weekly),
                ) => "out of or close to its weekly usage",
                (Some(cm_proto::TeamRestReason::Quota), None) => "reached its usage limit",
                _ => "failed to start its last tasks",
            };
            // Claude Manager starts it by itself then; nothing for the main account to do.
            match waiting.until {
                Some(until) => format!(
                    "every eligible helper rests ({why}) until {until}; it starts by itself then"
                ),
                None => format!("every eligible helper rests ({why})"),
            }
        }
    }
}

/// One line of `list_tasks`.
pub(in crate::team) fn row(job: &TeamJob, names: &Names) -> Value {
    let mut row = json!({
        "id": shown_id(job),
        "title": job.title,
        "state": state(job.state),
        "priority": priority(job.priority),
    });
    add_place(&mut row, job, names);
    if job.round > 0 {
        row["round"] = json!(job.round);
    }
    if let Some(waiting) = &job.waiting {
        row["waiting"] = json!(wait_reason(waiting, names));
    }
    if let Some(question) = &job.question {
        row["question"] = json!(question_for(question));
    }
    row
}

/// Who a question waits for, in a few words.
pub(super) fn question_for(question: &TeamQuestion) -> &'static str {
    match question.to {
        TeamQuestionTo::Main => "asks you (answer it)",
        TeamQuestionTo::Owner => "asks the user (the user answers it in Claude Manager)",
    }
}

/// The open question as the main account reads it.
pub(super) fn question(question: &TeamQuestion) -> Value {
    let mut shown = json!({
        "to": match question.to {
            TeamQuestionTo::Main => "main",
            TeamQuestionTo::Owner => "owner",
        },
        "kind": match question.kind {
            cm_proto::TeamQuestionKind::Material => "material",
            cm_proto::TeamQuestionKind::Decision => "decision",
            cm_proto::TeamQuestionKind::Review => "review",
        },
        "question": question.question,
    });
    if !question.options.is_empty() {
        shown["options"] = json!(question.options);
    }
    if let Some(evidence) = &question.evidence {
        shown["evidence"] = json!(evidence);
    }
    shown
}

/// Where `list_tasks` puts a task: what needs the main account first, then what runs, then
/// the queue in the order it starts, then what is over.
fn group(state: TeamJobState) -> u8 {
    match state {
        TeamJobState::Review | TeamJobState::WaitingAnswer => 0,
        TeamJobState::Failed => 1,
        TeamJobState::Paused => 2,
        TeamJobState::Starting | TeamJobState::Working | TeamJobState::Pausing => 3,
        TeamJobState::Queued | TeamJobState::ChangesRequested => 4,
        TeamJobState::Done | TeamJobState::Cancelled => 5,
    }
}

pub(in crate::team) fn sort(jobs: &mut [TeamJob]) {
    jobs.sort_by(|first, second| {
        group(first.state)
            .cmp(&group(second.state))
            .then_with(|| match group(first.state) {
                5 => Reverse(first.updated_at).cmp(&Reverse(second.updated_at)),
                _ => (first.priority, first.rank, first.created_at).cmp(&(
                    second.priority,
                    second.rank,
                    second.created_at,
                )),
            })
            .then_with(|| first.number.cmp(&second.number))
    });
}

/// Where a task stands, as the main account sees it. With `with_report`, a task that ran
/// also brings the helper's latest report and what its branch holds.
pub(in crate::team) async fn snapshot(
    team: &Team,
    id: &str,
    names: &Names,
    with_report: bool,
) -> Option<Value> {
    // The main account's Claude Code reads English whatever the app shows.
    let (job, base, elapsed, outcome) = {
        let board = team.board();
        let entry = board.get(id)?;
        (
            entry.view(Language::En),
            entry.base.clone(),
            entry.elapsed(),
            entry.outcome.clone(),
        )
    };
    let mut snapshot = json!({
        "id": shown_id(&job),
        "job": job.id,
        "title": job.title,
        "state": state(job.state),
        "priority": priority(job.priority),
    });
    add_place(&mut snapshot, &job, names);
    if !job.helper_name.is_empty() {
        snapshot["type"] = json!(if job.agent.is_some() {
            "agent"
        } else {
            "account"
        });
    }
    if !job.branch.is_empty() {
        snapshot["base"] = json!(base);
        snapshot["branch"] = json!(job.branch);
        snapshot["worktree"] = json!(shown(Path::new(&job.worktree)));
        snapshot["elapsedSeconds"] = json!(elapsed.as_secs());
    }
    if job.round > 0 {
        snapshot["round"] = json!(job.round);
    }
    if !job.depends_on.is_empty() {
        snapshot["dependsOn"] = json!(names.all(&job.depends_on));
    }
    if let Some(waiting) = &job.waiting {
        snapshot["waiting"] = json!(wait_reason(waiting, names));
    }
    if let Some(open) = &job.question {
        snapshot["question"] = question(open);
    }
    for (key, value) in [
        ("step", &job.step),
        ("model", &job.model),
        ("effort", &job.effort),
        ("note", &job.note),
    ] {
        if let Some(value) = value {
            snapshot[key] = json!(value);
        }
    }
    let has_report = matches!(
        job.state,
        TeamJobState::Review | TeamJobState::Done | TeamJobState::Failed
    );
    if with_report && has_report {
        if let Some(text) = team.report(id).await {
            snapshot["report"] = json!(report::returned(&text));
        }
        if let Some(outcome) = outcome {
            snapshot["diffStat"] = json!(outcome.diff_stat);
            snapshot["commits"] = json!(outcome.commits);
            snapshot["uncommitted"] = json!(outcome.uncommitted);
        }
    }
    Some(snapshot)
}
