//! Checks of what a main account or the user asks of the queue: new tasks, who may do them,
//! what they wait for, and their criteria.

use cm_model::InstanceId;
use cm_proto::{MAX_CRITERIA_BYTES, MAX_DEPENDENCIES, TeamEligibility, TeamNewTask, TeamPriority};
use std::collections::HashSet;

use super::super::board::Board;
use super::super::limits;
use super::super::roles::place::QueueKey;
use super::refs::{self, Reference};

/// A task checked and ready to queue.
pub(in crate::team) struct Checked {
    pub(in crate::team) title: String,
    pub(in crate::team) spec: String,
    pub(in crate::team) criteria: Option<String>,
    pub(in crate::team) priority: TeamPriority,
    pub(in crate::team) risk: cm_proto::TeamRisk,
    pub(in crate::team) eligibility: TeamEligibility,
    pub(in crate::team) depends_on: Vec<Dependency>,
    pub(in crate::team) base: String,
    pub(in crate::team) model: Option<String>,
    pub(in crate::team) effort: Option<String>,
}

pub(in crate::team) enum Dependency {
    Existing(String),
    /// 1-based, among the tasks of the same call.
    Earlier(usize),
}

/// Checks one new task against the main account's lists and its tasks so far.
pub(in crate::team) fn check(
    task: TeamNewTask,
    index: usize,
    board: &Board,
    queue: &QueueKey,
    helpers: &[InstanceId],
    agents: &[String],
) -> Result<Checked, String> {
    let title = limits::title(&task.title)?;
    limits::message(&task.task, "task")?;
    let criteria = task
        .criteria
        .as_deref()
        .map(criteria)
        .transpose()?
        .flatten();
    let eligibility = task.eligibility.unwrap_or_default();
    check_eligibility(&eligibility, helpers, agents)?;
    if task.depends_on.len() > MAX_DEPENDENCIES {
        return Err(format!("name at most {MAX_DEPENDENCIES} dependencies"));
    }
    let mut depends_on = Vec::new();
    for reference in &task.depends_on {
        let dependency = match refs::parse(reference) {
            Some(Reference::Position(position)) if position <= index => {
                Dependency::Earlier(position)
            }
            Some(Reference::Position(_)) => {
                return Err(format!(
                    "{} names no earlier task of this call",
                    super::super::stream::clean(reference, 20)
                ));
            }
            Some(_) => Dependency::Existing(board.resolve(queue, reference).ok_or_else(|| {
                format!(
                    "there is no task {} {}",
                    super::super::stream::clean(reference, 20),
                    of_queue(queue),
                )
            })?),
            None => {
                return Err(format!(
                    "{} is not a task id, a number such as T-0012, or #2",
                    super::super::stream::clean(reference, 20)
                ));
            }
        };
        depends_on.push(dependency);
    }
    Ok(Checked {
        title,
        spec: task.task,
        criteria,
        priority: task.priority.unwrap_or_default(),
        risk: task.risk.unwrap_or_default(),
        eligibility,
        depends_on,
        base: task
            .base
            .as_deref()
            .map(limits::base)
            .transpose()?
            .unwrap_or_else(|| "HEAD".to_owned()),
        model: task.model.as_deref().map(limits::model).transpose()?,
        effort: task
            .effort
            .as_deref()
            .map(limits::effort_word)
            .transpose()?,
    })
}

/// Whose tasks a reference was looked for among, for a refusal.
fn of_queue(queue: &QueueKey) -> &'static str {
    match queue {
        QueueKey::Leader(_) => "for this account",
        QueueKey::Team(_) => "in this team",
    }
}

/// Criteria as given; empty ones remove them.
pub(super) fn criteria(text: &str) -> Result<Option<String>, String> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    if text.len() > MAX_CRITERIA_BYTES {
        return Err("criteria are longer than 16 KiB".into());
    }
    if text.contains('\0') {
        return Err("criteria contain a NUL character".into());
    }
    Ok(Some(text.to_owned()))
}

/// Everyone eligibility names must be someone the main account lists.
pub(in crate::team) fn check_eligibility(
    eligibility: &TeamEligibility,
    helpers: &[InstanceId],
    agents: &[String],
) -> Result<(), String> {
    if eligibility.accounts.len() + eligibility.agents.len() + eligibility.kinds.len() > 64 {
        return Err("eligibility names too many".into());
    }
    if let Some(account) = eligibility
        .accounts
        .iter()
        .find(|account| !helpers.contains(account))
    {
        return Err(format!(
            "eligibility names {account}, which this account may not hand tasks to"
        ));
    }
    if let Some(agent) = eligibility
        .agents
        .iter()
        .find(|agent| !agents.contains(agent))
    {
        return Err(format!(
            "eligibility names the agent {}, which this account may not hand tasks to",
            super::super::stream::clean(agent, 40)
        ));
    }
    Ok(())
}

/// Dependencies of an existing task: tasks of the same main account, without cycles.
pub(super) fn dependencies(
    board: &Board,
    queue: &QueueKey,
    id: &str,
    references: &[String],
) -> Result<Vec<String>, String> {
    if references.len() > MAX_DEPENDENCIES {
        return Err(format!("name at most {MAX_DEPENDENCIES} dependencies"));
    }
    let mut resolved = Vec::new();
    for reference in references {
        let dependency = board.resolve(queue, reference).ok_or_else(|| {
            format!(
                "there is no task {} {}",
                super::super::stream::clean(reference, 20),
                of_queue(queue),
            )
        })?;
        if !resolved.contains(&dependency) {
            resolved.push(dependency);
        }
    }
    // A cycle: the task is reachable from what it would depend on.
    let mut seen = HashSet::new();
    let mut pending: Vec<String> = resolved.clone();
    while let Some(next) = pending.pop() {
        if next == id {
            return Err("those dependencies would make the tasks wait for each other".into());
        }
        if seen.insert(next.clone())
            && let Some(entry) = board.get(&next)
        {
            pending.extend(entry.job.depends_on.iter().cloned());
        }
    }
    Ok(resolved)
}

#[cfg(test)]
#[path = "checks_tests.rs"]
mod tests;
