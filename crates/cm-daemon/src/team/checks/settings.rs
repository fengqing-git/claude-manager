//! `team.projects`, `team.setProject`, `team.reviewPolicy`, `team.setReviewPolicy` and
//! `team.setRisk`. Check commands run on this computer for agents there, so only the person
//! sets them (the app or `cm`); the team tools never do.

use std::path::PathBuf;

use cm_model::InstanceId;
use cm_proto::{
    ApiError, DEFAULT_CHECK_TIMEOUT_MINUTES, InstanceTarget, MAX_CHECK_COMMAND_BYTES,
    MAX_CHECK_ROUNDS, MAX_CHECK_TIMEOUT_MINUTES, MAX_DIGEST_MINUTES, MAX_DIGEST_TASKS,
    SetTeamProject, SetTeamReviewPolicy, SetTeamRisk, TeamJob, TeamProject, TeamProjectsQuery,
    TeamReviewPolicy, TeamRisk,
};
use cm_store::{TeamProjectRecord, TeamReviewPolicyRecord};

use crate::daemon::Daemon;
use crate::resolve;
use crate::team::Team;
use crate::team::folders::{place, resolve_cwd};
use crate::team::handlers::answer;
use crate::team::jobs::Refusal;

pub(crate) async fn projects(
    daemon: &Daemon,
    params: TeamProjectsQuery,
) -> Result<Vec<TeamProject>, ApiError> {
    let instance = resolve::instance(daemon, &params.instance).await?;
    let id = instance.id;
    let records = daemon
        .store
        .call(move |store| store.team_projects(id))
        .await?;
    Ok(records.into_iter().map(project_view).collect())
}

pub(crate) async fn set_project(
    daemon: &Daemon,
    params: SetTeamProject,
) -> Result<TeamProject, ApiError> {
    let instance = resolve::instance(daemon, &params.instance).await?;
    let leader = instance.id;
    let folder = repository(daemon, leader, params.folder).await?;
    let command = params
        .check_command
        .map(|command| checked_command(&command))
        .transpose()?;
    if let Some(minutes) = params.check_timeout_minutes
        && !(1..=MAX_CHECK_TIMEOUT_MINUTES).contains(&minutes)
    {
        return Err(ApiError::invalid_request(format!(
            "the check's time limit is 1 to {MAX_CHECK_TIMEOUT_MINUTES} minutes"
        )));
    }
    let saved = {
        let folder = folder.clone();
        daemon
            .store
            .call(move |store| {
                let mut project =
                    store
                        .team_project(leader, &folder)?
                        .unwrap_or(TeamProjectRecord {
                            leader,
                            folder: folder.clone(),
                            check_command: None,
                            check_timeout_minutes: DEFAULT_CHECK_TIMEOUT_MINUTES,
                        });
                if let Some(command) = command {
                    project.check_command = command;
                }
                if let Some(minutes) = params.check_timeout_minutes {
                    project.check_timeout_minutes = minutes;
                }
                store.set_team_project(&project)?;
                Ok(project)
            })
            .await?
    };
    tracing::info!(
        instance = %leader,
        has_check = saved.check_command.is_some(),
        minutes = saved.check_timeout_minutes,
        "changed a project's check"
    );
    Ok(project_view(saved))
}

pub(crate) async fn review_policy(
    daemon: &Daemon,
    params: InstanceTarget,
) -> Result<TeamReviewPolicy, ApiError> {
    let instance = resolve::instance(daemon, &params.instance).await?;
    let id = instance.id;
    let record = daemon
        .store
        .call(move |store| store.team_review_policy(id))
        .await?;
    Ok(policy_view(id, record))
}

pub(crate) async fn set_review_policy(
    daemon: &Daemon,
    params: SetTeamReviewPolicy,
) -> Result<TeamReviewPolicy, ApiError> {
    let instance = resolve::instance(daemon, &params.instance).await?;
    let id = instance.id;
    within("checkRounds", params.check_rounds, 1, MAX_CHECK_ROUNDS)?;
    within(
        "digestMinutes",
        params.digest_minutes,
        0,
        MAX_DIGEST_MINUTES,
    )?;
    within("digestTasks", params.digest_tasks, 1, MAX_DIGEST_TASKS)?;
    let record = daemon
        .store
        .call(move |store| {
            let mut policy = store.team_review_policy(id)?;
            policy.check_rounds = params.check_rounds.unwrap_or(policy.check_rounds);
            policy.digest_minutes = params.digest_minutes.unwrap_or(policy.digest_minutes);
            policy.digest_tasks = params.digest_tasks.unwrap_or(policy.digest_tasks);
            store.set_team_review_policy(id, &policy)?;
            Ok(policy)
        })
        .await?;
    tracing::info!(
        instance = %id,
        check_rounds = record.check_rounds,
        digest_minutes = record.digest_minutes,
        digest_tasks = record.digest_tasks,
        "changed how often an account is woken for review"
    );
    daemon.team.kick();
    Ok(policy_view(id, record))
}

pub(crate) async fn set_risk(daemon: &Daemon, params: SetTeamRisk) -> Result<TeamJob, ApiError> {
    answer(
        &params.job,
        daemon.team.set_risk(&params.job, params.risk).await,
    )
}

impl Team {
    /// Marks a task high-risk (its review wakes the main account at once) or not, and keeps
    /// that.
    pub(in crate::team) async fn set_risk(
        &self,
        id: &str,
        risk: TeamRisk,
    ) -> Result<TeamJob, Refusal> {
        if !self.board().contains(id) {
            return Err(Refusal::Unknown);
        }
        if !self.keep_risk(id, risk).await {
            return Err(Refusal::NotNow(
                "Claude Manager could not keep the task's risk".to_owned(),
            ));
        }
        let job = self
            .change(id, false, |entry| entry.job.risk = risk)
            .await
            .ok_or(Refusal::Unknown)?;
        tracing::info!(job = id, risk = ?risk, "a task's risk changed");
        self.kick();
        Ok(job)
    }

    /// Stores the task's stated risk (`normal` states none); false when that failed.
    pub(in crate::team) async fn keep_risk(&self, id: &str, risk: TeamRisk) -> bool {
        let (job, level) = (id.to_owned(), risk_word(risk));
        let kept = self
            .store
            .call(move |store| store.set_team_job_risk(&job, level))
            .await;
        if let Err(error) = &kept {
            tracing::warn!(job = id, code = %error.code, "could not keep a task's risk");
        }
        kept.is_ok()
    }

    /// Puts the kept risks on the tasks read when the daemon started.
    pub(crate) async fn recall_risks(&self) {
        let levels = match self.store.call(|store| store.team_job_risk_levels()).await {
            Ok(levels) => levels,
            Err(error) => {
                tracing::warn!(code = %error.code, "could not read the tasks' risks");
                return;
            }
        };
        let mut board = self.board();
        for (id, level) in &levels {
            let risk = match level.as_str() {
                "low" => TeamRisk::Low,
                "medium" => TeamRisk::Medium,
                "high" => TeamRisk::High,
                _ => continue,
            };
            if let Some(entry) = board.get_mut(id) {
                entry.job.risk = risk;
            }
        }
    }

    /// The checks a task of `team` working in `repository` may name: the ids of its
    /// project's list (驗收清單, `docs/team-dispatch.md`〈任務驗收從允許清單挑〉), in order.
    pub(in crate::team) async fn allowed_checks(
        &self,
        team: &str,
        repository: &std::path::Path,
    ) -> Vec<String> {
        let folder = repository.display().to_string();
        self.project_checks(team, &folder)
            .await
            .into_iter()
            .map(|check| check.id)
            .collect()
    }
}

/// How the store keeps a stated risk; `None` for one nobody stated.
fn risk_word(risk: TeamRisk) -> Option<&'static str> {
    match risk {
        TeamRisk::Normal => None,
        TeamRisk::Low => Some("low"),
        TeamRisk::Medium => Some("medium"),
        TeamRisk::High => Some("high"),
    }
}

/// The git repository around `folder`, which must be in a folder shared with `leader`, as
/// tasks name it.
async fn repository(
    daemon: &Daemon,
    leader: InstanceId,
    folder: String,
) -> Result<String, ApiError> {
    let folders = daemon.store.call(|store| store.list_folders()).await?;
    let found = tokio::task::spawn_blocking(move || {
        let resolved = resolve_cwd(&PathBuf::from(folder), &folders, leader)?;
        Ok::<_, String>(place(&resolved, &folders, leader)?.repository)
    })
    .await
    .map_err(|_| ApiError::internal("the folder could not be checked"))?
    .map_err(ApiError::invalid_request)?;
    Ok(found.display().to_string())
}

/// `Some(None)` removes the command.
fn checked_command(command: &str) -> Result<Option<String>, ApiError> {
    let command = command.trim();
    if command.is_empty() {
        return Ok(None);
    }
    if command.len() > MAX_CHECK_COMMAND_BYTES {
        return Err(ApiError::invalid_request(format!(
            "the check command is longer than {MAX_CHECK_COMMAND_BYTES} bytes"
        )));
    }
    if command.contains('\0') {
        return Err(ApiError::invalid_request(
            "the check command is not valid text",
        ));
    }
    Ok(Some(command.to_owned()))
}

fn within(name: &str, value: Option<u32>, low: u32, high: u32) -> Result<(), ApiError> {
    match value {
        Some(value) if !(low..=high).contains(&value) => Err(ApiError::invalid_request(format!(
            "{name} is {low} to {high}"
        ))
        .with_param("field", name)),
        _ => Ok(()),
    }
}

fn project_view(record: TeamProjectRecord) -> TeamProject {
    TeamProject {
        instance: record.leader,
        folder: record.folder,
        check_command: record.check_command,
        check_timeout_minutes: record.check_timeout_minutes,
    }
}

fn policy_view(instance: InstanceId, record: TeamReviewPolicyRecord) -> TeamReviewPolicy {
    TeamReviewPolicy {
        instance,
        check_rounds: record.check_rounds,
        digest_minutes: record.digest_minutes,
        digest_tasks: record.digest_tasks,
    }
}
