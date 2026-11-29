//! The `team` tools' arguments: read strictly and checked against the limits before anything
//! is looked up. Names of helpers and tasks are resolved later, against what the account has.

#[path = "tools_work.rs"]
pub(in crate::team) mod work;

use std::collections::HashSet;

use cm_proto::{
    MAX_CRITERIA_BYTES, MAX_DEPENDENCIES, MAX_NEW_TASKS, MAX_REVIEW_BYTES, TaskPlatform, TaskSize,
    TeamJobState, TeamPriority, TeamRisk, TeamWork, TeamWorkerKind, WorkKind, WorkerEngine,
};
use serde::Deserialize;
use serde::de::{DeserializeOwned, IgnoredAny};
use serde_json::{Value, json};

use crate::team::orders::refs::{self, Reference};
use crate::team::{limits, stream};

/// The most task and criteria text one `create_tasks` call carries.
pub(in crate::team) const MAX_CALL_BYTES: usize = 512 * 1024;
/// Longest name of a helper or a task the tools take.
const MAX_REFERENCE_CHARS: usize = 200;

pub(in crate::team) fn parse<T: DeserializeOwned>(arguments: Value) -> Result<T, String> {
    let arguments = if arguments.is_null() {
        json!({})
    } else {
        arguments
    };
    serde_json::from_value(arguments).map_err(|error| {
        format!(
            "the arguments are not valid: {}",
            stream::clean(&error.to_string(), 200)
        )
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::team) struct CreateArguments {
    pub(in crate::team) tasks: Vec<NewTaskArguments>,
    pub(in crate::team) folder: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::team) struct NewTaskArguments {
    pub(super) title: String,
    pub(super) task: String,
    /// A team's role (id or name): required from a 監工, refused from an account's own tools.
    pub(super) role: Option<String>,
    pub(super) criteria: Option<String>,
    pub(super) priority: Option<TeamPriority>,
    pub(super) risk: Option<TeamRisk>,
    pub(super) eligibility: Option<EligibilityArguments>,
    #[serde(default)]
    pub(super) depends_on: Vec<String>,
    pub(super) base: Option<String>,
    pub(super) model: Option<String>,
    pub(super) effort: Option<String>,
    /// What the work is (a team's task only): `docs/team-dispatch.md`〈任務描述〉.
    pub(super) kind: Option<WorkKind>,
    pub(super) size: Option<TaskSize>,
    pub(super) platform: Option<TaskPlatform>,
    #[serde(default)]
    pub(super) areas: Vec<String>,
    pub(super) engine: Option<WorkerEngine>,
    #[serde(default)]
    pub(super) checks: Vec<String>,
    pub(super) estimate_minutes: Option<u32>,
    #[serde(default)]
    pub(super) no_conflict_with: Vec<String>,
    pub(super) milestone: Option<String>,
    /// Accepted and ignored, whatever it holds: tasks have no time limit, and conversations
    /// from before still pass it.
    #[serde(default, rename = "timeout_minutes")]
    _timeout_minutes: Option<IgnoredAny>,
}

/// Who may do a task, as the main account names them.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::team) struct EligibilityArguments {
    #[serde(default)]
    pub(in crate::team) accounts: Vec<String>,
    #[serde(default)]
    pub(in crate::team) agents: Vec<String>,
    #[serde(default)]
    pub(in crate::team) kinds: Vec<TeamWorkerKind>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DelegateArguments {
    pub(super) account: Option<String>,
    pub(super) agent: Option<String>,
    pub(super) task: String,
    pub(super) title: String,
    pub(super) criteria: Option<String>,
    pub(super) priority: Option<TeamPriority>,
    pub(super) model: Option<String>,
    pub(super) effort: Option<String>,
    pub(super) base: Option<String>,
    /// Accepted and ignored, whatever it holds: tasks have no time limit, and conversations
    /// from before still pass it.
    #[serde(default, rename = "timeout_minutes")]
    _timeout_minutes: Option<IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ListArguments {
    pub(super) states: Option<Vec<String>>,
    pub(super) priority: Option<TeamPriority>,
    pub(super) worker: Option<String>,
    pub(super) role: Option<String>,
    pub(super) limit: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct UpdateArguments {
    pub(super) job: String,
    pub(super) title: Option<String>,
    pub(super) task: Option<String>,
    pub(super) criteria: Option<String>,
    pub(super) priority: Option<TeamPriority>,
    pub(super) risk: Option<TeamRisk>,
    pub(super) eligibility: Option<EligibilityArguments>,
    pub(super) depends_on: Option<Vec<String>>,
    /// Another role of its team, while it waits.
    pub(super) role: Option<String>,
    /// What the work is (a team's task only); each replaces what the task said.
    pub(super) kind: Option<WorkKind>,
    pub(super) size: Option<TaskSize>,
    pub(super) platform: Option<TaskPlatform>,
    pub(super) areas: Option<Vec<String>>,
    pub(super) engine: Option<WorkerEngine>,
    pub(super) checks: Option<Vec<String>>,
    pub(super) estimate_minutes: Option<u32>,
    pub(super) no_conflict_with: Option<Vec<String>>,
    pub(super) milestone: Option<String>,
}

impl UpdateArguments {
    pub(super) fn given_work(&mut self) -> work::GivenWork {
        work::GivenWork {
            kind: self.kind.take(),
            size: self.size.take(),
            platform: self.platform.take(),
            areas: self.areas.take(),
            engine: self.engine.take(),
            checks: self.checks.take(),
            estimate_minutes: self.estimate_minutes.take(),
            no_conflict_with: self.no_conflict_with.take(),
            milestone: self.milestone.take(),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MoveArguments {
    pub(super) job: String,
    pub(super) before: Option<String>,
    pub(super) priority: Option<TeamPriority>,
}

/// Most tasks one `accept` call takes.
pub(super) const MAX_ACCEPTED: usize = 64;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AcceptArguments {
    pub(super) job: Option<String>,
    pub(super) jobs: Option<Vec<String>>,
    pub(super) note: Option<String>,
}

/// The tasks one `accept` call names: one alone (`job`), or several (`jobs`).
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Accepting {
    One(String),
    Many(Vec<String>),
}

impl AcceptArguments {
    /// Exactly one of `job` and `jobs`; each named once, at most [`MAX_ACCEPTED`].
    pub(super) fn accepting(&self) -> Result<Accepting, String> {
        match (&self.job, &self.jobs) {
            (Some(job), None) => Ok(Accepting::One(job.clone())),
            (None, Some(jobs)) => {
                if jobs.is_empty() {
                    return Err("jobs is empty: name the tasks to accept".into());
                }
                if jobs.len() > MAX_ACCEPTED {
                    return Err(format!(
                        "accept takes at most {MAX_ACCEPTED} tasks a call; accept the rest with another call"
                    ));
                }
                let mut seen = HashSet::new();
                let mut named = Vec::with_capacity(jobs.len());
                for job in jobs {
                    if job.trim().is_empty() || job.chars().count() > MAX_REFERENCE_CHARS {
                        return Err(format!("jobs: {} is not a task id", stream::clean(job, 40)));
                    }
                    if seen.insert(job.trim().to_owned()) {
                        named.push(job.trim().to_owned());
                    }
                }
                Ok(Accepting::Many(named))
            }
            (Some(_), Some(_)) => Err("give job or jobs, not both".into()),
            (None, None) => Err("give job, or jobs to accept several".into()),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SendBackArguments {
    pub(super) job: String,
    pub(super) feedback: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AnswerArguments {
    pub(super) job: String,
    pub(super) answer: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReassignArguments {
    pub(super) job: String,
    pub(super) eligibility: Option<EligibilityArguments>,
    /// A member of its role, by name, to take it next.
    pub(super) to: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct WaitArguments {
    pub(super) jobs: Option<Vec<String>>,
    pub(super) wait_ms: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct JobArguments {
    pub(super) job: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MessageArguments {
    pub(super) job: String,
    pub(super) message: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::team) struct NoArguments {}

/// A dependency of a new task: an existing task, or another task of the same call.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(in crate::team) enum Dependency {
    /// By id or number, as written.
    Task(String),
    /// Its position in the call, from 0.
    Sibling(usize),
}

/// A new task, checked; who may do it and what it waits for are still names.
#[derive(Debug)]
pub(in crate::team) struct CheckedTask {
    pub(in crate::team) title: String,
    pub(in crate::team) task: String,
    pub(in crate::team) role: Option<String>,
    pub(in crate::team) criteria: Option<String>,
    pub(in crate::team) priority: TeamPriority,
    pub(in crate::team) risk: TeamRisk,
    pub(in crate::team) eligibility: EligibilityArguments,
    pub(in crate::team) depends_on: Vec<Dependency>,
    pub(in crate::team) base: Option<String>,
    pub(in crate::team) model: Option<String>,
    pub(in crate::team) effort: Option<String>,
    /// What the work is, its form checked (`roles::create::work`); a team's task only.
    pub(in crate::team) work: Option<TeamWork>,
}

/// Checks a `create_tasks` call: how many tasks and how much text, each task's fields, and
/// that the tasks of the call do not wait for each other in a circle.
pub(in crate::team) fn check_new_tasks(
    tasks: Vec<NewTaskArguments>,
) -> Result<Vec<CheckedTask>, String> {
    if tasks.is_empty() {
        return Err("give at least one task".into());
    }
    if tasks.len() > MAX_NEW_TASKS {
        return Err(format!(
            "give at most {MAX_NEW_TASKS} tasks a call; add the rest with another call"
        ));
    }
    let bytes = tasks
        .iter()
        .map(|task| task.task.len() + task.criteria.as_ref().map_or(0, String::len))
        .fold(0, usize::saturating_add);
    if bytes > MAX_CALL_BYTES {
        return Err(
            "the tasks of one call may hold at most 512 KiB of text; split them over several calls"
                .into(),
        );
    }
    let count = tasks.len();
    let checked = tasks
        .into_iter()
        .enumerate()
        .map(|(at, task)| {
            check_new_task(task, at, count).map_err(|error| format!("task #{}: {error}", at + 1))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if let Some(at) = circle(&checked) {
        return Err(format!(
            "task #{}: the tasks of this call depend on each other in a circle",
            at + 1
        ));
    }
    Ok(checked)
}

fn check_new_task(task: NewTaskArguments, at: usize, count: usize) -> Result<CheckedTask, String> {
    limits::message(&task.task, "task")?;
    let title = limits::title(&task.title)?;
    let criteria = task
        .criteria
        .as_deref()
        .map(criteria)
        .transpose()?
        .flatten();
    let eligibility = task.eligibility.unwrap_or_default();
    check_eligibility(&eligibility)?;
    let depends_on = dependencies(&task.depends_on, Some((at, count)))?;
    let role = match task.role.as_deref().map(str::trim) {
        Some(role) if role.is_empty() || role.chars().count() > MAX_REFERENCE_CHARS => {
            return Err(format!("{} is not a role", stream::clean(role, 40)));
        }
        role => role.map(str::to_owned),
    };
    let work = work::GivenWork {
        kind: task.kind,
        size: task.size,
        platform: task.platform,
        areas: work::listed(task.areas),
        engine: task.engine,
        checks: work::listed(task.checks),
        estimate_minutes: task.estimate_minutes,
        no_conflict_with: work::listed(task.no_conflict_with),
        milestone: task.milestone,
    }
    .new_work()
    .map(crate::team::roles::create::work::checked)
    .transpose()?;
    Ok(CheckedTask {
        title,
        task: task.task,
        role,
        criteria,
        priority: task.priority.unwrap_or_default(),
        risk: task.risk.unwrap_or_default(),
        eligibility,
        depends_on,
        base: task.base.as_deref().map(limits::base).transpose()?,
        model: task.model.as_deref().map(limits::model).transpose()?,
        effort: task
            .effort
            .as_deref()
            .map(limits::effort_word)
            .transpose()?,
        work,
    })
}

/// Acceptance criteria: `None` when there is no text.
pub(in crate::team) fn criteria(text: &str) -> Result<Option<String>, String> {
    if text.len() > MAX_CRITERIA_BYTES {
        return Err("criteria are longer than 16 KiB".into());
    }
    if text.contains('\0') {
        return Err("criteria contain a NUL character".into());
    }
    let text = text.trim();
    Ok((!text.is_empty()).then(|| text.to_owned()))
}

/// Feedback or an acceptance note; `None` when there is no text.
pub(super) fn review(text: &str, what: &str) -> Result<Option<String>, String> {
    if text.len() > MAX_REVIEW_BYTES {
        return Err(format!("{what} is longer than 16 KiB"));
    }
    if text.contains('\0') {
        return Err(format!("{what} contains a NUL character"));
    }
    let text = text.trim();
    Ok((!text.is_empty()).then(|| text.to_owned()))
}

pub(in crate::team) fn check_eligibility(eligibility: &EligibilityArguments) -> Result<(), String> {
    for (names, what) in [
        (&eligibility.accounts, "accounts"),
        (&eligibility.agents, "agents"),
    ] {
        if names.len() > MAX_DEPENDENCIES {
            return Err(format!(
                "eligibility names at most {MAX_DEPENDENCIES} {what}"
            ));
        }
        if let Some(name) = names
            .iter()
            .find(|name| name.trim().is_empty() || name.chars().count() > MAX_REFERENCE_CHARS)
        {
            return Err(format!(
                "eligibility {what}: {} is not a name",
                stream::clean(name, 40)
            ));
        }
    }
    Ok(())
}

/// Dependencies as named; `#n` only within a call of `count` tasks, never the task at `at`.
pub(in crate::team) fn dependencies(
    names: &[String],
    within: Option<(usize, usize)>,
) -> Result<Vec<Dependency>, String> {
    if names.len() > MAX_DEPENDENCIES {
        return Err(format!("depends_on names at most {MAX_DEPENDENCIES} tasks"));
    }
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    for name in names {
        let unknown = || {
            format!(
                "depends_on: {} is not a task id such as T-0042",
                stream::clean(name, 20)
            )
        };
        let dependency = match (refs::parse(name).ok_or_else(unknown)?, within) {
            (Reference::Position(position), Some((at, count))) => {
                if position > count {
                    return Err(format!(
                        "depends_on: {} is not one of the {count} tasks of this call",
                        stream::clean(name, 20)
                    ));
                }
                if position - 1 == at {
                    return Err("a task cannot depend on itself".into());
                }
                Dependency::Sibling(position - 1)
            }
            (Reference::Position(_), None) => {
                return Err("depends_on: #n names a task of the same create_tasks call".into());
            }
            (Reference::Id(_) | Reference::Number(_), _) => {
                Dependency::Task(name.trim().to_owned())
            }
        };
        if seen.insert(dependency.clone()) {
            found.push(dependency);
        }
    }
    Ok(found)
}

/// A task of the call that waits for itself through others, if any.
fn circle(tasks: &[CheckedTask]) -> Option<usize> {
    #[derive(Clone, Copy, PartialEq)]
    enum Mark {
        New,
        Open,
        Done,
    }
    fn visit(at: usize, tasks: &[CheckedTask], marks: &mut [Mark]) -> bool {
        match marks[at] {
            Mark::Open => return true,
            Mark::Done => return false,
            Mark::New => {}
        }
        marks[at] = Mark::Open;
        let is_circle = tasks[at]
            .depends_on
            .iter()
            .any(|dependency| match dependency {
                Dependency::Sibling(other) => visit(*other, tasks, marks),
                Dependency::Task(_) => false,
            });
        marks[at] = Mark::Done;
        is_circle
    }
    let mut marks = vec![Mark::New; tasks.len()];
    (0..tasks.len()).find(|at| visit(*at, tasks, &mut marks))
}

/// The states `list_tasks` takes, by the names the tools use.
pub(super) fn states(names: &[String]) -> Result<Vec<TeamJobState>, String> {
    if names.len() > 16 {
        return Err("list at most 16 states".into());
    }
    names
        .iter()
        .map(|name| {
            super::view::STATES
                .iter()
                .find(|(_, known)| known == name)
                .map(|(state, _)| *state)
                .ok_or_else(|| format!("{} is not a task state", stream::clean(name, 30)))
        })
        .collect()
}
