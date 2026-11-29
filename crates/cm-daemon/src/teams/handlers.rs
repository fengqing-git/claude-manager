//! `teams.*` methods for the teams themselves: settings, roles, members, memory and role
//! pictures (part A of `docs/role-teams.md`). Every change is checked here, kept by
//! [`super::Teams::change`] and announced as `teams.changed`.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_proto::{
    ApiError, DeleteTeam, DeleteTeamJobs, ErrorCode, LEAD_ROLE, MAX_AVATAR_INPUT_BYTES,
    MAX_DELETED_JOBS, MAX_ROLE_MEMBERS, MAX_TEAM_ROLES, MAX_TEAMS, MoveTeamRole, NewTeam,
    NewTeamRole, SetTeamMembers, SetTeamMemory, SetTeamRoleImage, Team, TeamJob, TeamJobState,
    TeamMember, TeamMemberRef, TeamMemory, TeamMemoryAuthor, TeamRoleAvatar, TeamRoleImage,
    TeamRolePreset, TeamRoleTarget, TeamRules, TeamTarget, UpdateTeam, UpdateTeamRole,
};
use cm_store::{TeamMemberRecord, TeamRecord, TeamRoleRecord};
use jiff::Timestamp;

use super::{convert, data, picture, team_not_found, validate};
use crate::avatar::picture as pictures;
use crate::daemon::Daemon;
use crate::errors::{Chain, api, internal};

const ID_CHARACTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";

pub(crate) async fn list(daemon: &Daemon) -> Result<Vec<Team>, ApiError> {
    Ok(daemon.teams.list())
}

pub(crate) async fn create(daemon: &Daemon, params: NewTeam) -> Result<Team, ApiError> {
    let name = validate::team_name(&params.name)?;
    let folders = checked_folders(daemon, params.folders).await?;
    let teams = daemon.teams.list();
    if teams.len() >= MAX_TEAMS {
        return Err(ApiError::invalid_request(format!(
            "Claude Manager keeps at most {MAX_TEAMS} teams"
        ))
        .with_param("reason", "too_many_teams")
        .with_param("limit", MAX_TEAMS));
    }
    let id = short_id(b'g', |id| teams.iter().any(|team| team.id == id))?;
    let now = Timestamp::now();
    let rules = TeamRules::default();
    let presets: &[TeamRolePreset] = if params.with_presets {
        &TeamRolePreset::ALL
    } else {
        &[TeamRolePreset::Lead]
    };
    let record = TeamRecord {
        id,
        name: Some(name),
        from_account: None,
        folders,
        five_hour_switches: rules.five_hour_switches,
        failures_switch: rules.failures_switch,
        failures_before_switch: rules.failures_before_switch,
        factory_running: true,
        roles: presets.iter().map(|preset| preset_role(*preset)).collect(),
        dispatch: cm_store::TeamDispatchRecord::default(),
        created_at: now,
        updated_at: now,
    };
    let team = daemon.teams.add(record).await?;
    tracing::info!(team = %team.id, roles = team.roles.len(), "made a team");
    Ok(team)
}

pub(crate) async fn update(daemon: &Daemon, params: UpdateTeam) -> Result<Team, ApiError> {
    validate::team_id(&params.team)?;
    let name = params
        .name
        .as_deref()
        .map(validate::team_name)
        .transpose()?;
    let rules = params.rules.map(validate::rules).transpose()?;
    let folders = match params.folders {
        Some(folders) => Some(checked_folders(daemon, folders).await?),
        None => None,
    };
    let team = daemon
        .teams
        .change(&params.team, |record| {
            if let Some(name) = name {
                record.name = Some(name);
            }
            if let Some(folders) = folders {
                record.folders = folders;
            }
            if let Some(rules) = rules {
                record.five_hour_switches = rules.five_hour_switches;
                record.failures_switch = rules.failures_switch;
                record.failures_before_switch = rules.failures_before_switch;
            }
            if let Some(running) = params.factory_running {
                record.factory_running = running;
            }
            Ok(())
        })
        .await?;
    tracing::info!(team = %team.id, factory_running = team.factory_running, "changed a team's settings");
    scheduler_kick(daemon);
    Ok(team)
}

pub(crate) async fn delete(daemon: &Daemon, params: DeleteTeam) -> Result<(), ApiError> {
    validate::team_id(&params.team)?;
    if daemon.teams.get(&params.team).is_none() {
        return Err(team_not_found(&params.team));
    }
    let jobs: Vec<TeamJob> = team_jobs(daemon, &params.team);
    let running = jobs.iter().filter(|job| is_running(job.state)).count();
    let goals = daemon.leads.running_goals(&params.team);
    if (running > 0 || goals > 0) && !params.cancel {
        return Err(ApiError::new(
            ErrorCode::Busy,
            "the team has tasks or main conversations running",
        )
        .with_param("tasks", running)
        .with_param("goals", goals));
    }
    if params.cancel {
        daemon.leads.end_team(&params.team).await;
    }
    let ids: Vec<String> = jobs.into_iter().map(|job| job.id).collect();
    for chunk in ids.chunks(MAX_DELETED_JOBS) {
        let answer = crate::team::delete(
            daemon,
            DeleteTeamJobs {
                jobs: chunk.to_vec(),
                cancel: params.cancel,
                clean: false,
                force: false,
            },
        )
        .await?;
        if let Some(refused) = answer.refused.first() {
            return Err(ApiError::new(
                ErrorCode::Busy,
                format!(
                    "a task of the team could not be deleted: {}",
                    refused.message
                ),
            )
            .with_param("job", &refused.job));
        }
    }
    daemon.teams.remove(&params.team).await?;
    tracing::info!(team = %params.team, tasks = ids.len(), "deleted a team");
    scheduler_kick(daemon);
    Ok(())
}

pub(crate) async fn add_role(daemon: &Daemon, params: NewTeamRole) -> Result<Team, ApiError> {
    validate::team_id(&params.team)?;
    let name = validate::role_name(&params.name)?;
    let duty = validate::duty(&params.duty)?;
    let avatar = validate::avatar(params.avatar, None)?;
    let model = validate::option_name("model", params.model)?;
    let effort = validate::option_name("effort", params.effort)?;
    super::dispatch::check_kinds("kinds", &params.kinds)?;
    let kinds = (!params.kinds.is_empty())
        .then(|| convert::stored_kinds(Some(&params.kinds)))
        .flatten();
    let before = params.before;
    let team = daemon
        .teams
        .change(&params.team, move |record| {
            if record.roles.len() >= MAX_TEAM_ROLES {
                return Err(ApiError::invalid_request(format!(
                    "a team has at most {MAX_TEAM_ROLES} roles"
                ))
                .with_param("reason", "too_many_roles")
                .with_param("limit", MAX_TEAM_ROLES));
            }
            let id = short_id(b'r', |id| record.roles.iter().any(|role| role.id == id))?;
            let at = position(record, before.as_deref())?;
            record.roles.insert(
                at,
                TeamRoleRecord {
                    id,
                    preset: None,
                    name: Some(name),
                    duty: Some(duty),
                    avatar: convert::stored_avatar(&avatar),
                    model,
                    effort,
                    five_hour_switches: params.rules.five_hour_switches,
                    failures_switch: params.rules.failures_switch,
                    kinds,
                    members: Vec::new(),
                },
            );
            Ok(())
        })
        .await?;
    tracing::info!(team = %team.id, "added a role");
    Ok(team)
}

pub(crate) async fn update_role(daemon: &Daemon, params: UpdateTeamRole) -> Result<Team, ApiError> {
    validate::team_id(&params.team)?;
    validate::role_id(&params.role)?;
    let name = params
        .name
        .as_deref()
        .map(validate::role_name)
        .transpose()?;
    let duty = params.duty.as_deref().map(validate::duty).transpose()?;
    let model = validate::option_name("model", params.model)?;
    let effort = validate::option_name("effort", params.effort)?;
    let role_id = params.role.clone();
    let mut dropped_picture = false;
    let team = daemon
        .teams
        .change(&params.team, |record| {
            let role = find_role(record, &role_id)?;
            if role.preset.is_none() && (name.is_none() || duty.is_none()) {
                return Err(ApiError::invalid_request(
                    "a role you added keeps a name and a duty of its own",
                )
                .with_param("reason", "custom_role_needs_text"));
            }
            let current = convert::avatar_of(
                &role.avatar,
                role.preset.as_deref().and_then(TeamRolePreset::from_id),
            );
            let avatar = validate::avatar(params.avatar, Some(&current))?;
            dropped_picture = matches!(current, TeamRoleAvatar::Image { .. })
                && !matches!(avatar, TeamRoleAvatar::Image { .. });
            role.name = name;
            role.duty = duty;
            role.avatar = convert::stored_avatar(&avatar);
            role.model = model;
            role.effort = effort;
            role.five_hour_switches = params.rules.five_hour_switches;
            role.failures_switch = params.rules.failures_switch;
            Ok(())
        })
        .await?;
    if dropped_picture {
        forget_picture(daemon, &params.team, &params.role).await;
    }
    tracing::info!(team = %team.id, role = %params.role, "changed a role");
    scheduler_kick(daemon);
    Ok(team)
}

pub(crate) async fn remove_role(daemon: &Daemon, params: TeamRoleTarget) -> Result<Team, ApiError> {
    validate::team_id(&params.team)?;
    validate::role_id(&params.role)?;
    if params.role == LEAD_ROLE {
        return Err(
            ApiError::invalid_request("監工 stays in every team").with_param("reason", "lead_role")
        );
    }
    // From the check to the deletion no task goes to the role, so none is left behind in it.
    let _closing = daemon
        .team
        .close_role(&params.team, &params.role)
        .map_err(|unfinished| {
            ApiError::invalid_request("the role has unfinished tasks")
                .with_param("reason", "role_in_use")
                .with_param("tasks", unfinished)
        })?;
    let team = daemon
        .teams
        .change(&params.team, |record| {
            find_role(record, &params.role)?;
            record.roles.retain(|role| role.id != params.role);
            Ok(())
        })
        .await?;
    forget_picture(daemon, &params.team, &params.role).await;
    tracing::info!(team = %team.id, role = %params.role, "removed a role");
    scheduler_kick(daemon);
    Ok(team)
}

pub(crate) async fn move_role(daemon: &Daemon, params: MoveTeamRole) -> Result<Team, ApiError> {
    validate::team_id(&params.team)?;
    validate::role_id(&params.role)?;
    if params.role == LEAD_ROLE {
        return Err(
            ApiError::invalid_request("監工 is always first").with_param("reason", "lead_role")
        );
    }
    daemon
        .teams
        .change(&params.team, |record| {
            find_role(record, &params.role)?;
            if params.before.as_deref() == Some(params.role.as_str()) {
                return Ok(());
            }
            let at = record
                .roles
                .iter()
                .position(|role| role.id == params.role)
                .ok_or_else(|| role_not_found(&params.role))?;
            let moving = record.roles.remove(at);
            let to = match position(record, params.before.as_deref()) {
                Ok(to) => to,
                Err(error) => {
                    record.roles.insert(at, moving);
                    return Err(error);
                }
            };
            record.roles.insert(to, moving);
            Ok(())
        })
        .await
}

pub(crate) async fn set_role_image(
    daemon: &Daemon,
    params: SetTeamRoleImage,
) -> Result<Team, ApiError> {
    validate::team_id(&params.team)?;
    validate::role_id(&params.role)?;
    if params.image.len() as u64 > MAX_AVATAR_INPUT_BYTES.div_ceil(3) * 4 + 4 {
        return Err(pictures::invalid("the picture is larger than 10 MB"));
    }
    let team = daemon
        .teams
        .get(&params.team)
        .ok_or_else(|| team_not_found(&params.team))?;
    if !team.roles.iter().any(|role| role.id == params.role) {
        return Err(role_not_found(&params.role));
    }
    if !daemon.teams.take_upload() {
        return Err(ApiError::new(
            ErrorCode::Busy,
            "too many pictures in a minute; try again shortly",
        )
        .with_param("reason", "rate_limited"));
    }
    let bytes = STANDARD
        .decode(params.image.trim())
        .map_err(|_| pictures::invalid("the picture is not base64"))?;
    drop(params.image);
    let picture = pictures::prepare(bytes, params.crop).await?;
    let root = daemon.teams.folder.clone();
    let staged = {
        let (root, team, png) = (root.clone(), params.team.clone(), picture.png);
        tokio::task::spawn_blocking(move || picture::stage(&root, &team, &png))
            .await
            .map_err(api)?
            .map_err(|error| internal("could not save the role's picture", &error))?
    };
    let version = picture.version;
    let mut previous = None;
    let changed = daemon
        .teams
        .change(&params.team, |record| {
            let role = find_role(record, &params.role)?;
            previous = Some(role.avatar.clone());
            role.avatar = convert::stored_avatar(&TeamRoleAvatar::Image {
                version: version.clone(),
            });
            Ok(())
        })
        .await?;
    let published = {
        let (team, role) = (params.team.clone(), params.role.clone());
        tokio::task::spawn_blocking(move || picture::publish(staged, &root, &team, &role))
            .await
            .map_err(api)?
    };
    if let Err(error) = published {
        if let Some(previous) = previous {
            let undone = daemon
                .teams
                .change(&params.team, |record| {
                    if let Ok(role) = find_role(record, &params.role) {
                        role.avatar = previous;
                    }
                    Ok(())
                })
                .await;
            if let Err(undo) = undone {
                tracing::warn!(team = %params.team, code = %undo.code, "could not restore a role's avatar");
            }
        }
        return Err(internal("could not save the role's picture", &error));
    }
    tracing::info!(team = %params.team, role = %params.role, version, "set a role's picture");
    Ok(changed)
}

pub(crate) async fn role_image(
    daemon: &Daemon,
    params: TeamRoleTarget,
) -> Result<Option<TeamRoleImage>, ApiError> {
    validate::team_id(&params.team)?;
    validate::role_id(&params.role)?;
    let team = daemon
        .teams
        .get(&params.team)
        .ok_or_else(|| team_not_found(&params.team))?;
    let role = team
        .roles
        .iter()
        .find(|role| role.id == params.role)
        .ok_or_else(|| role_not_found(&params.role))?;
    if !matches!(role.avatar, TeamRoleAvatar::Image { .. }) {
        return Ok(None);
    }
    let root = daemon.teams.folder.clone();
    let read =
        tokio::task::spawn_blocking(move || picture::read(&root, &params.team, &params.role))
            .await
            .map_err(api)?;
    let png = match read {
        Ok(png) => png,
        Err(error) => {
            tracing::warn!(team = %team.id, error = %Chain(&error), "could not read a role's picture");
            None
        }
    };
    Ok(png.map(|png| TeamRoleImage {
        version: pictures::version_of(&png),
        data_url: format!("data:image/png;base64,{}", STANDARD.encode(&png)),
    }))
}

pub(crate) async fn set_members(daemon: &Daemon, params: SetTeamMembers) -> Result<Team, ApiError> {
    validate::team_id(&params.team)?;
    validate::role_id(&params.role)?;
    if params.members.len() > MAX_ROLE_MEMBERS {
        return Err(ApiError::invalid_request(format!(
            "a role has at most {MAX_ROLE_MEMBERS} members"
        ))
        .with_param("reason", "too_many_members")
        .with_param("limit", MAX_ROLE_MEMBERS));
    }
    // What each member has in this role now, kept without asking it again: a list of models
    // that changed since, or one that cannot be read now, never blocks reordering.
    let current: Vec<TeamMember> = daemon
        .teams
        .get(&params.team)
        .and_then(|team| team.roles.into_iter().find(|role| role.id == params.role))
        .map(|role| role.members)
        .unwrap_or_default();
    let mut members: Vec<TeamMemberRecord> = Vec::with_capacity(params.members.len());
    for member in params.members {
        let concurrency = validate::concurrency(member.concurrency)?;
        let choice = validate::member_choice(member.model, member.effort)?;
        if params.role == LEAD_ROLE && matches!(member.worker, TeamMemberRef::Agent(_)) {
            return Err(ApiError::invalid_request(
                "only accounts can be 監工: they take the main conversation over",
            )
            .with_param("reason", "agent_lead"));
        }
        let worker = convert::worker_record(&member.worker);
        if let TeamMemberRef::Agent(id) = &member.worker
            && (id.is_empty() || id.len() > 64)
        {
            return Err(ApiError::not_found("agent", id));
        }
        if members.iter().any(|kept| kept.worker == worker) {
            return Err(
                ApiError::invalid_request("a worker is in a role at most once")
                    .with_param("reason", "duplicate_member")
                    .with_param("worker", worker.key()),
            );
        }
        if !validate::is_kept(&current, &member.worker, &choice) {
            daemon
                .team
                .check_member_choice(&member.worker, &choice)
                .await?;
        }
        members.push(TeamMemberRecord {
            worker,
            name: String::new(),
            concurrency,
            model: choice.model,
            effort: choice.effort,
        });
    }
    let count = members.len();
    let team = daemon
        .teams
        .change(&params.team, |record| {
            find_role(record, &params.role)?.members = members;
            Ok(())
        })
        .await?;
    tracing::info!(team = %team.id, role = %params.role, members = count, "changed a role's members");
    scheduler_kick(daemon);
    Ok(team)
}

pub(crate) async fn memory(daemon: &Daemon, params: TeamTarget) -> Result<TeamMemory, ApiError> {
    validate::team_id(&params.team)?;
    daemon.teams.memory(&params.team).await
}

pub(crate) async fn set_memory(
    daemon: &Daemon,
    params: SetTeamMemory,
) -> Result<TeamMemory, ApiError> {
    validate::team_id(&params.team)?;
    data::write_memory(
        &daemon.store,
        &daemon.events,
        &params.team,
        params.text,
        params.revision,
        TeamMemoryAuthor::User,
    )
    .await
}

/// A preset role as a new team has it: the preset's name, duty and avatar, no members.
pub(super) fn preset_role(preset: TeamRolePreset) -> TeamRoleRecord {
    TeamRoleRecord {
        id: preset.id().to_owned(),
        preset: Some(preset.id().to_owned()),
        name: None,
        duty: None,
        avatar: convert::stored_avatar(&preset.default_avatar()),
        model: None,
        effort: None,
        five_hour_switches: None,
        failures_switch: None,
        kinds: None,
        members: Vec::new(),
    }
}

/// Where a role goes before `before` (last without it); never before 監工.
fn position(record: &TeamRecord, before: Option<&str>) -> Result<usize, ApiError> {
    match before {
        None => Ok(record.roles.len()),
        Some(LEAD_ROLE) => {
            Err(ApiError::invalid_request("監工 is always first").with_param("reason", "lead_role"))
        }
        Some(before) => record
            .roles
            .iter()
            .position(|role| role.id == before)
            .ok_or_else(|| role_not_found(before)),
    }
}

fn find_role<'a>(
    record: &'a mut TeamRecord,
    role: &str,
) -> Result<&'a mut TeamRoleRecord, ApiError> {
    record
        .roles
        .iter_mut()
        .find(|found| found.id == role)
        .ok_or_else(|| role_not_found(role))
}

fn role_not_found(role: &str) -> ApiError {
    ApiError::not_found("role", role)
}

/// A new id: `prefix` and five lowercase letters or digits that `is_taken` does not know.
pub(super) fn short_id(prefix: u8, is_taken: impl Fn(&str) -> bool) -> Result<String, ApiError> {
    (0..64)
        .find_map(|_| {
            let mut random = [0u8; 5];
            getrandom::fill(&mut random).ok()?;
            let id: String = std::iter::once(char::from(prefix))
                .chain(random.iter().map(|byte| {
                    char::from(ID_CHARACTERS[usize::from(*byte) % ID_CHARACTERS.len()])
                }))
                .collect();
            (!is_taken(&id)).then_some(id)
        })
        .ok_or_else(|| ApiError::internal("could not make an id"))
}

async fn checked_folders(daemon: &Daemon, folders: Vec<String>) -> Result<Vec<String>, ApiError> {
    if folders.is_empty() {
        return Ok(folders);
    }
    let shared = daemon.store.call(|store| store.list_folders()).await?;
    tokio::task::spawn_blocking(move || validate::folders(folders, &shared))
        .await
        .map_err(|_| ApiError::internal("the folders could not be checked"))?
}

/// The team's tasks as the scheduler holds them.
fn team_jobs(daemon: &Daemon, team: &str) -> Vec<TeamJob> {
    crate::team::jobs(daemon)
        .into_iter()
        .filter(|job| job.place.as_ref().is_some_and(|place| place.team == team))
        .collect()
}

fn is_running(state: TeamJobState) -> bool {
    matches!(
        state,
        TeamJobState::Starting | TeamJobState::Working | TeamJobState::Pausing
    )
}

async fn forget_picture(daemon: &Daemon, team: &str, role: &str) {
    let (root, team, role) = (
        daemon.teams.folder.clone(),
        team.to_owned(),
        role.to_owned(),
    );
    let removed =
        tokio::task::spawn_blocking(move || picture::remove_role(&root, &team, &role)).await;
    if let Ok(Err(error)) = removed {
        tracing::warn!(error = %Chain(&error), "could not remove a role's picture");
    }
}

/// The scheduler plans again at once after a change of teams; it also follows
/// [`super::Teams::subscribe`].
fn scheduler_kick(daemon: &Daemon) {
    daemon.team.kick();
}
