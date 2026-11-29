//! `teams.projects`, `teams.setProject`, `teams.reviewPolicy` and `teams.setReviewPolicy`: each
//! team's check commands (驗收指令), each project's list of checks (驗收清單,
//! `docs/team-dispatch.md`〈任務驗收從允許清單挑〉) and how often its 監工 is woken, with the limits
//! of the old per-account settings. Only the person sets them; the team tools never do.

use std::collections::BTreeMap;
use std::path::Path;

use cm_proto::{
    ApiError, DEFAULT_CHECK_TIMEOUT_MINUTES, MAX_CHECK_COMMAND_BYTES, MAX_CHECK_NAME_CHARS,
    MAX_CHECK_ROUNDS, MAX_CHECK_TIMEOUT_MINUTES, MAX_DIGEST_MINUTES, MAX_DIGEST_TASKS,
    MAX_PROJECT_CHECKS, SetTeamsProject, SetTeamsReviewPolicy, TeamCheckDef, TeamCheckWhen,
    TeamTarget, TeamsProject, TeamsReviewPolicy, is_check_id,
};
use cm_store::{TeamCheckDefRecord, TeamCheckRecord, TeamReviewPolicyRecord};

use super::validate;
use crate::daemon::Daemon;
use crate::mcp::is_within;

pub(crate) async fn projects(
    daemon: &Daemon,
    params: TeamTarget,
) -> Result<Vec<TeamsProject>, ApiError> {
    validate::team_id(&params.team)?;
    let (records, lists) = daemon
        .store
        .call(move |store| {
            Ok((
                store.teams_checks(&params.team)?,
                store.team_check_def_lists(&params.team)?,
            ))
        })
        .await?;
    Ok(project_views(records, lists))
}

pub(crate) async fn set_project(
    daemon: &Daemon,
    params: SetTeamsProject,
) -> Result<TeamsProject, ApiError> {
    validate::team_id(&params.team)?;
    let team = daemon
        .teams
        .get(&params.team)
        .ok_or_else(|| super::team_not_found(&params.team))?;
    if params.checks.is_some()
        && (params.check_command.is_some() || params.check_timeout_minutes.is_some())
    {
        return Err(ApiError::invalid_request(
            "give the list of checks, or checkCommand and checkTimeoutMinutes, not both",
        )
        .with_param("field", "checks")
        .with_param("reason", "both"));
    }
    if let Some(checks) = params.checks {
        let checks = checked_list(checks)?;
        return set_list(daemon, team, params.folder, checks).await;
    }
    let command = params
        .check_command
        .map(|command| checked_command(&command))
        .transpose()?;
    if let Some(minutes) = params.check_timeout_minutes
        && !(1..=MAX_CHECK_TIMEOUT_MINUTES).contains(&minutes)
    {
        return Err(ApiError::invalid_request(format!(
            "the check's time limit is 1 to {MAX_CHECK_TIMEOUT_MINUTES} minutes"
        ))
        .with_param("field", "checkTimeoutMinutes"));
    }
    let shared = daemon.store.call(|store| store.list_folders()).await?;
    let folder = params.folder;
    let repository =
        tokio::task::spawn_blocking(move || repository(&folder, &team.folders, &shared))
            .await
            .map_err(|_| ApiError::internal("the folder could not be checked"))??;
    let id = team.id.clone();
    let saved = daemon
        .store
        .call(move |store| {
            let mut check = store
                .teams_check(&id, &repository)?
                .unwrap_or(TeamCheckRecord {
                    team: id.clone(),
                    folder: repository.clone(),
                    check_command: None,
                    check_timeout_minutes: DEFAULT_CHECK_TIMEOUT_MINUTES,
                });
            if let Some(command) = command {
                check.check_command = command;
            }
            if let Some(minutes) = params.check_timeout_minutes {
                check.check_timeout_minutes = minutes;
            }
            store.set_teams_check(&check)?;
            let checks = store.team_check_defs(&id, &repository)?;
            Ok((check, checks))
        })
        .await?;
    let (saved, checks) = saved;
    tracing::info!(
        team = %saved.team,
        has_check = saved.check_command.is_some(),
        minutes = saved.check_timeout_minutes,
        "changed a team project's check"
    );
    let mut project = project_view(saved);
    project.checks = checks.into_iter().filter_map(check_def_view).collect();
    Ok(project)
}

/// Replaces the project's whole list of checks (only the person, from the app); its `default`
/// keeps the old check command in step (the store's).
async fn set_list(
    daemon: &Daemon,
    team: cm_proto::Team,
    folder: String,
    checks: Vec<TeamCheckDef>,
) -> Result<TeamsProject, ApiError> {
    let shared = daemon.store.call(|store| store.list_folders()).await?;
    let repository =
        tokio::task::spawn_blocking(move || repository(&folder, &team.folders, &shared))
            .await
            .map_err(|_| ApiError::internal("the folder could not be checked"))??;
    let id = team.id.clone();
    let records: Vec<TeamCheckDefRecord> = checks.iter().map(stored_check_def).collect();
    let (saved, kept) = daemon
        .store
        .call(move |store| {
            store.set_team_check_defs(&id, &repository, &records)?;
            let saved = store
                .teams_check(&id, &repository)?
                .unwrap_or(TeamCheckRecord {
                    team: id.clone(),
                    folder: repository.clone(),
                    check_command: None,
                    check_timeout_minutes: DEFAULT_CHECK_TIMEOUT_MINUTES,
                });
            Ok((saved, store.team_check_defs(&id, &repository)?))
        })
        .await?;
    tracing::info!(
        team = %saved.team,
        checks = kept.len(),
        "changed a team project's list of checks"
    );
    let mut project = project_view(saved);
    project.checks = kept.into_iter().filter_map(check_def_view).collect();
    Ok(project)
}

/// Why a list of checks is refused: `field: checks`, the check's `index` and a `reason`.
fn refused_check(index: Option<usize>, reason: &str, message: String) -> ApiError {
    let error = ApiError::invalid_request(message)
        .with_param("field", "checks")
        .with_param("reason", reason);
    match index {
        Some(index) => error.with_param("index", index),
        None => error,
    }
}

/// The list as the person gave it, each check trimmed and within its limits.
fn checked_list(list: Vec<TeamCheckDef>) -> Result<Vec<TeamCheckDef>, ApiError> {
    if list.len() > MAX_PROJECT_CHECKS {
        return Err(refused_check(
            None,
            "too_long",
            format!("a project lists at most {MAX_PROJECT_CHECKS} checks"),
        )
        .with_param("limit", MAX_PROJECT_CHECKS));
    }
    let mut kept: Vec<TeamCheckDef> = Vec::with_capacity(list.len());
    for (index, check) in list.into_iter().enumerate() {
        let at = Some(index);
        if !is_check_id(&check.id) {
            return Err(refused_check(
                at,
                "bad_id",
                "a check's id is 1 to 32 lowercase letters, digits, - or _".into(),
            ));
        }
        if kept.iter().any(|earlier| earlier.id == check.id) {
            return Err(refused_check(
                at,
                "repeated",
                format!("the id {} is given twice", check.id),
            ));
        }
        let name = match check.name.as_deref().map(str::trim) {
            Some("") | None => None,
            Some(name)
                if name.chars().count() > MAX_CHECK_NAME_CHARS
                    || name.chars().any(char::is_control) =>
            {
                return Err(refused_check(
                    at,
                    "bad_name",
                    format!(
                        "a check's name is one line of at most {MAX_CHECK_NAME_CHARS} characters"
                    ),
                ));
            }
            Some(name) => Some(name.to_owned()),
        };
        // An empty command, or one with NUL, is refused as out of its length (the app's word).
        let command = check.command.trim();
        if command.is_empty() || command.contains('\0') {
            return Err(refused_check(
                at,
                "too_long",
                format!("a check's command is 1 to {MAX_CHECK_COMMAND_BYTES} bytes of text"),
            )
            .with_param("limit", MAX_CHECK_COMMAND_BYTES));
        }
        if command.len() > MAX_CHECK_COMMAND_BYTES {
            return Err(refused_check(
                at,
                "too_long",
                format!("a check's command is at most {MAX_CHECK_COMMAND_BYTES} bytes"),
            )
            .with_param("limit", MAX_CHECK_COMMAND_BYTES));
        }
        if !(1..=MAX_CHECK_TIMEOUT_MINUTES).contains(&check.timeout_minutes) {
            return Err(refused_check(
                at,
                "out_of_range",
                format!("a check's time limit is 1 to {MAX_CHECK_TIMEOUT_MINUTES} minutes"),
            ));
        }
        if check.when.is_empty() {
            return Err(refused_check(
                at,
                "no_when",
                "a check runs after tasks, merges or the final check: give at least one".into(),
            ));
        }
        let mut when: Vec<TeamCheckWhen> = Vec::with_capacity(check.when.len());
        for one in check.when {
            if when.contains(&one) {
                return Err(refused_check(
                    at,
                    "repeated",
                    "a check names each of task, merge and final once".into(),
                ));
            }
            when.push(one);
        }
        kept.push(TeamCheckDef {
            id: check.id,
            name,
            command: command.to_owned(),
            timeout_minutes: check.timeout_minutes,
            platform: check.platform,
            when,
        });
    }
    Ok(kept)
}

pub(crate) async fn review_policy(
    daemon: &Daemon,
    params: TeamTarget,
) -> Result<TeamsReviewPolicy, ApiError> {
    validate::team_id(&params.team)?;
    super::data::review_policy(&daemon.store, &params.team).await
}

pub(crate) async fn set_review_policy(
    daemon: &Daemon,
    params: SetTeamsReviewPolicy,
) -> Result<TeamsReviewPolicy, ApiError> {
    validate::team_id(&params.team)?;
    within("checkRounds", params.check_rounds, 1, MAX_CHECK_ROUNDS)?;
    within(
        "digestMinutes",
        params.digest_minutes,
        0,
        MAX_DIGEST_MINUTES,
    )?;
    within("digestTasks", params.digest_tasks, 1, MAX_DIGEST_TASKS)?;
    let team = params.team.clone();
    let record = daemon
        .store
        .call(move |store| {
            let mut policy = store.teams_review_policy(&team)?;
            policy.check_rounds = params.check_rounds.unwrap_or(policy.check_rounds);
            policy.digest_minutes = params.digest_minutes.unwrap_or(policy.digest_minutes);
            policy.digest_tasks = params.digest_tasks.unwrap_or(policy.digest_tasks);
            store.set_teams_review_policy(&team, &policy)?;
            Ok(policy)
        })
        .await?;
    tracing::info!(
        team = %params.team,
        check_rounds = record.check_rounds,
        digest_minutes = record.digest_minutes,
        digest_tasks = record.digest_tasks,
        "changed how often a team's 監工 is woken for review"
    );
    daemon.team.kick();
    Ok(policy_view(&params.team, record))
}

/// The git repository around `folder`, which must lie in one of the team's folders, as tasks
/// name it. Blocking.
fn repository(
    folder: &str,
    team_folders: &[String],
    shared: &[cm_store::FolderRecord],
) -> Result<String, ApiError> {
    let refused = || {
        ApiError::invalid_request(format!(
            "{folder} is not a git repository in one of the team's folders"
        ))
        .with_param("field", "folder")
    };
    let resolved = validate::folder_in_shared(folder, shared).map_err(|_| refused())?;
    if !team_folders
        .iter()
        .any(|root| is_within(&resolved, Path::new(root)))
    {
        return Err(refused());
    }
    let root = validate::shared_folder(&resolved, shared).ok_or_else(refused)?;
    let root = validate::plain(Path::new(&root.folder.path));
    let repository = resolved
        .ancestors()
        .take_while(|ancestor| is_within(ancestor, &root))
        .find(|ancestor| std::fs::symlink_metadata(ancestor.join(".git")).is_ok())
        .ok_or_else(refused)?;
    Ok(repository.display().to_string())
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
        ))
        .with_param("field", "checkCommand"));
    }
    if command.contains('\0') {
        return Err(
            ApiError::invalid_request("the check command is not valid text")
                .with_param("field", "checkCommand"),
        );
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

pub(crate) fn project_view(record: TeamCheckRecord) -> TeamsProject {
    TeamsProject {
        team: record.team,
        folder: record.folder,
        check_command: record.check_command,
        check_timeout_minutes: record.check_timeout_minutes,
        checks: Vec::new(),
    }
}

/// Every project of the team with settings or a list of checks, by folder.
pub(crate) fn project_views(
    records: Vec<TeamCheckRecord>,
    mut lists: BTreeMap<String, Vec<TeamCheckDefRecord>>,
) -> Vec<TeamsProject> {
    let team = records.first().map(|record| record.team.clone());
    let mut projects: Vec<TeamsProject> = records
        .into_iter()
        .map(|record| {
            let checks = lists.remove(&record.folder).unwrap_or_default();
            let mut project = project_view(record);
            project.checks = checks.into_iter().filter_map(check_def_view).collect();
            project
        })
        .collect();
    // A list kept without its project's row (written by a newer daemon) still shows.
    if let Some(team) = team {
        for (folder, checks) in lists {
            projects.push(TeamsProject {
                team: team.clone(),
                folder,
                check_command: None,
                check_timeout_minutes: DEFAULT_CHECK_TIMEOUT_MINUTES,
                checks: checks.into_iter().filter_map(check_def_view).collect(),
            });
        }
    }
    projects.sort_by(|first, second| first.folder.cmp(&second.folder));
    projects
}

/// A check of a project's list as the protocol says it; `None` with a platform this daemon
/// does not know.
pub(crate) fn check_def_view(record: TeamCheckDefRecord) -> Option<TeamCheckDef> {
    let platform = match record.platform.as_deref() {
        Some(word) => Some(super::convert::from_word(word)?),
        None => None,
    };
    let when = [
        (record.on_task, TeamCheckWhen::Task),
        (record.on_merge, TeamCheckWhen::Merge),
        (record.on_final, TeamCheckWhen::Final),
    ]
    .into_iter()
    .filter_map(|(is_on, when)| is_on.then_some(when))
    .collect();
    Some(TeamCheckDef {
        id: record.id,
        name: record.name,
        command: record.command,
        timeout_minutes: record.timeout_minutes,
        platform,
        when,
    })
}

/// What the store keeps of a check the person wrote (checked by the caller).
pub(crate) fn stored_check_def(check: &TeamCheckDef) -> TeamCheckDefRecord {
    TeamCheckDefRecord {
        id: check.id.clone(),
        name: check.name.clone(),
        command: check.command.clone(),
        timeout_minutes: check.timeout_minutes,
        platform: check.platform.as_ref().map(super::convert::word),
        on_task: check.when.contains(&TeamCheckWhen::Task),
        on_merge: check.when.contains(&TeamCheckWhen::Merge),
        on_final: check.when.contains(&TeamCheckWhen::Final),
    }
}

pub(crate) fn policy_view(team: &str, record: TeamReviewPolicyRecord) -> TeamsReviewPolicy {
    TeamsReviewPolicy {
        team: team.to_owned(),
        check_rounds: record.check_rounds,
        digest_minutes: record.digest_minutes,
        digest_tasks: record.digest_tasks,
    }
}
