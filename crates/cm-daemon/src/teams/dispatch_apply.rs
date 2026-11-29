//! Applying a suggestion card (`teams.actOnSuggestion {apply: true}`,
//! `docs/team-dispatch.md`〈建議卡〉): with [`SUGGESTING`] held the card's action changes the
//! team first, as the person's own change would; only then is the card `applied`. A refused
//! action leaves the card open. The tasks waiting on it are routed again once the lock is free.

use cm_proto::{
    ApiError, ErrorCode, Event, LEAD_ROLE, MAX_ROLE_MEMBERS, MAX_TEAM_ROLES, TeamMemberName,
    TeamMemberRef, TeamRolePreset, TeamSuggestion, TeamSuggestionAction, TeamSuggestionState,
};
use cm_store::{TeamMemberRecord, TeamRecord, TeamRoleRecord};
use jiff::Timestamp;

use super::super::{convert, handlers};
use super::{SUGGESTING, view};
use crate::daemon::Daemon;
use crate::events::EventBus;
use crate::store_handle::StoreHandle;
use crate::teams::Teams;

pub(super) async fn apply(daemon: &Daemon, id: &str) -> Result<TeamSuggestion, ApiError> {
    let suggestion = applied(&daemon.teams, &daemon.store, &daemon.events, id).await?;
    daemon.team.kick();
    tracing::info!(team = %suggestion.team, suggestion = %suggestion.id, "applied a suggestion");
    daemon.team.reroute_team(&suggestion.team).await;
    Ok(suggestion)
}

/// Does what the open card `id` suggests and records it applied, telling everyone; with
/// [`SUGGESTING`] held throughout.
pub(super) async fn applied(
    teams: &Teams,
    store: &StoreHandle,
    events: &EventBus,
    id: &str,
) -> Result<TeamSuggestion, ApiError> {
    let _suggesting = SUGGESTING.lock().await;
    let card = open_card(store, id).await?;
    act(teams, store, &card).await?;
    let decided = {
        let id = id.to_owned();
        store
            .call(move |store| store.decide_team_suggestion(&id, "applied", Timestamp::now()))
            .await?
    };
    let suggestion = decided
        .as_ref()
        .and_then(view)
        .ok_or_else(|| ApiError::internal("the suggestion could not be read"))?;
    events.publish(Event::TeamsSuggestion(Box::new(suggestion.clone())));
    Ok(suggestion)
}

/// The card `id`, which must be open.
async fn open_card(store: &StoreHandle, id: &str) -> Result<TeamSuggestion, ApiError> {
    let wanted = id.to_owned();
    let record = store
        .call(move |store| store.team_suggestion(&wanted))
        .await?
        .ok_or_else(|| ApiError::not_found("suggestion", id))?;
    let card =
        view(&record).ok_or_else(|| ApiError::internal("the suggestion could not be read"))?;
    if card.state != TeamSuggestionState::Open {
        return Err(super::already_decided(id));
    }
    Ok(card)
}

/// Does what `card` suggests to its team.
async fn act(teams: &Teams, store: &StoreHandle, card: &TeamSuggestion) -> Result<(), ApiError> {
    match &card.action {
        TeamSuggestionAction::AddMember { role, worker } => {
            is_known(store, worker).await?;
            let (role, worker) = (role.clone(), worker.worker.clone());
            teams
                .change(&card.team, move |record| {
                    let found = role_of(record, &role)?;
                    add_member(found, &worker)
                })
                .await?;
        }
        TeamSuggestionAction::AddRole { preset, worker } => {
            if *preset == TeamRolePreset::Lead {
                return Err(ApiError::invalid_request("監工 is in every team already")
                    .with_param("reason", "lead_role"));
            }
            if let Some(worker) = worker {
                is_known(store, worker).await?;
            }
            let (preset, worker) = (*preset, worker.as_ref().map(|worker| worker.worker.clone()));
            teams
                .change(&card.team, move |record| {
                    let at = match record.roles.iter().position(|role| role.id == preset.id()) {
                        Some(at) => at,
                        None => {
                            if record.roles.len() >= MAX_TEAM_ROLES {
                                return Err(ApiError::invalid_request(format!(
                                    "a team has at most {MAX_TEAM_ROLES} roles"
                                ))
                                .with_param("reason", "too_many_roles")
                                .with_param("limit", MAX_TEAM_ROLES));
                            }
                            record.roles.push(handlers::preset_role(preset));
                            record.roles.len() - 1
                        }
                    };
                    match &worker {
                        Some(worker) => add_member(&mut record.roles[at], worker),
                        None => Ok(()),
                    }
                })
                .await?;
        }
        TeamSuggestionAction::AddKind { role, kind } => {
            let (role, kind) = (role.clone(), *kind);
            teams
                .change(&card.team, move |record| {
                    let found = role_of(record, &role)?;
                    let preset = found.preset.as_deref().and_then(TeamRolePreset::from_id);
                    let (mut kinds, _) = convert::kinds_view(found.kinds.as_deref(), preset);
                    if !kinds.contains(&kind) {
                        kinds.push(kind);
                    }
                    found.kinds = convert::stored_kinds(Some(&kinds));
                    Ok(())
                })
                .await?;
        }
        TeamSuggestionAction::AllowBorrowing => {
            teams
                .change(&card.team, |record| {
                    let mut policy = convert::dispatch_view(&record.dispatch);
                    policy.allow_borrowing = true;
                    record.dispatch = convert::stored_dispatch(&policy);
                    Ok(())
                })
                .await?;
        }
        // The app takes the person to 陣容; nothing changes here.
        TeamSuggestionAction::OpenLineup { .. } => {}
    }
    Ok(())
}

/// A role of the team that is not 監工.
fn role_of<'a>(record: &'a mut TeamRecord, role: &str) -> Result<&'a mut TeamRoleRecord, ApiError> {
    if role == LEAD_ROLE {
        return Err(ApiError::invalid_request(
            "監工 runs the main conversations and takes no tasks",
        )
        .with_param("reason", "lead_role"));
    }
    record
        .roles
        .iter_mut()
        .find(|found| found.id == role)
        .ok_or_else(|| ApiError::not_found("role", role))
}

/// Adds `worker` last to `role`, taking one task at a time; nothing when it is in it already.
fn add_member(role: &mut TeamRoleRecord, worker: &TeamMemberRef) -> Result<(), ApiError> {
    let stored = convert::worker_record(worker);
    if role.members.iter().any(|member| member.worker == stored) {
        return Ok(());
    }
    if role.members.len() >= MAX_ROLE_MEMBERS {
        return Err(ApiError::invalid_request(format!(
            "a role has at most {MAX_ROLE_MEMBERS} members"
        ))
        .with_param("reason", "too_many_members")
        .with_param("limit", MAX_ROLE_MEMBERS));
    }
    role.members.push(TeamMemberRecord {
        worker: stored,
        name: String::new(),
        concurrency: 1,
        model: None,
        effort: None,
    });
    Ok(())
}

/// The account or agent a card names must still be on this computer; when it is not, the
/// person reads its name, not its key.
async fn is_known(store: &StoreHandle, worker: &TeamMemberName) -> Result<(), ApiError> {
    let wanted = worker.worker.clone();
    let is_there = store
        .call(move |store| match &wanted {
            TeamMemberRef::Account(id) => Ok(store.instance(*id)?.is_some()),
            TeamMemberRef::Agent(id) => Ok(store.host_agent(id)?.is_some()),
        })
        .await?;
    if is_there {
        return Ok(());
    }
    let name = worker.name.trim();
    let (message, named) = if name.is_empty() {
        (
            "the member this card suggests is no longer on this computer".to_owned(),
            "the member",
        )
    } else {
        (format!("{name} is no longer on this computer"), name)
    };
    Err(ApiError::new(ErrorCode::NotFound, message)
        .with_param("what", "member")
        .with_param("reference", named)
        .with_param("reason", "member_gone"))
}
