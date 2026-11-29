//! `teams.goals`, `teams.startGoal`, `teams.openGoal` and `teams.updateGoal`.

use std::sync::Arc;

use cm_proto::{
    ApiError, StartTeamGoal, TeamGoal, TeamGoalState, TeamGoalTarget, TeamTarget, UpdateTeamGoal,
    is_goal_id, is_team_id,
};
use cm_store::TeamGoalRecord;
use jiff::Timestamp;

use super::{SETTLE_WAIT, first, goal_not_found, goals};
use crate::daemon::Daemon;
use crate::teams::team_not_found;

fn checked_team(daemon: &Daemon, team: &str) -> Result<cm_proto::Team, ApiError> {
    if !is_team_id(team) {
        return Err(team_not_found("?"));
    }
    daemon.teams.get(team).ok_or_else(|| team_not_found(team))
}

async fn record(daemon: &Daemon, goal: &str) -> Result<TeamGoalRecord, ApiError> {
    if !is_goal_id(goal) {
        return Err(goal_not_found(goal));
    }
    let id = goal.to_owned();
    daemon
        .store
        .call(move |store| store.team_goal(&id))
        .await?
        .ok_or_else(|| goal_not_found(goal))
}

/// Waits until the goal's task decided who runs it.
async fn settled(receiver: tokio::sync::oneshot::Receiver<()>) {
    let _ = tokio::time::timeout(SETTLE_WAIT, receiver).await;
}

pub(crate) async fn goals(daemon: &Daemon, params: TeamTarget) -> Result<Vec<TeamGoal>, ApiError> {
    checked_team(daemon, &params.team)?;
    let team = params.team.clone();
    let records = daemon
        .store
        .call(move |store| store.team_goals(&team))
        .await?;
    let mut views = Vec::with_capacity(records.len());
    for record in &records {
        views.push(daemon.leads.view(daemon, record).await);
    }
    Ok(views)
}

pub(crate) async fn start_goal(
    daemon: &Arc<Daemon>,
    params: StartTeamGoal,
) -> Result<TeamGoal, ApiError> {
    let team = checked_team(daemon, &params.team)?;
    goals::checked_text(&params.text)?;
    let folder = match &params.folder {
        Some(folder) if team.folders.contains(folder) => folder.clone(),
        Some(_) => {
            return Err(
                ApiError::invalid_request("the folder is not one of the team's")
                    .with_param("reason", "not_a_team_folder"),
            );
        }
        None => team.folders.first().cloned().ok_or_else(|| {
            ApiError::invalid_request("the team has no folder to work in yet")
                .with_param("reason", "no_folder")
        })?,
    };
    let title = goals::title_of(&params.text);
    let taken: Vec<String> = daemon
        .store
        .call(|store| store.all_team_goals())
        .await?
        .into_iter()
        .map(|goal| goal.id)
        .collect();
    let id = goals::new_id(|id| taken.iter().any(|taken| taken == id))?;
    let now = Timestamp::now();
    let record = TeamGoalRecord {
        id: id.clone(),
        team: team.id.clone(),
        title: if title.is_empty() {
            "Goal".to_owned()
        } else {
            title
        },
        folder,
        session: None,
        lead: None,
        state: goals::state_name(TeamGoalState::Starting).to_owned(),
        is_archived: false,
        lead_changes: "[]".to_owned(),
        created_at: now,
        updated_at: now,
    };
    let folder = super::Leads::first_folder(daemon);
    let (goal, text) = (id.clone(), params.text.clone());
    tokio::task::spawn_blocking(move || first::keep(&folder, &goal, &text))
        .await
        .map_err(|error| crate::errors::internal("could not keep the first message", &error))?
        .map_err(|error| crate::errors::internal("could not keep the first message", &error))?;
    let kept = record.clone();
    daemon
        .store
        .call(move |store| store.save_team_goal(&kept))
        .await?;
    tracing::info!(team = team.id, goal = id, "a team started a goal");
    let (reply, receiver) = tokio::sync::oneshot::channel();
    daemon.leads.ensure_slot(daemon, &record, Some(reply));
    settled(receiver).await;
    let record = self::record(daemon, &id).await?;
    Ok(daemon.leads.view(daemon, &record).await)
}

pub(crate) async fn open_goal(
    daemon: &Arc<Daemon>,
    params: TeamGoalTarget,
) -> Result<TeamGoal, ApiError> {
    let record = record(daemon, &params.goal).await?;
    if !record.is_archived && daemon.teams.get(&record.team).is_some() {
        daemon.leads.guard.reset(&record.id);
        let (reply, receiver) = tokio::sync::oneshot::channel();
        daemon.leads.ensure_slot(daemon, &record, Some(reply));
        settled(receiver).await;
    }
    let record = self::record(daemon, &params.goal).await?;
    Ok(daemon.leads.view(daemon, &record).await)
}

pub(crate) async fn update_goal(
    daemon: &Daemon,
    params: UpdateTeamGoal,
) -> Result<TeamGoal, ApiError> {
    let before = record(daemon, &params.goal).await?;
    let title = params
        .title
        .as_deref()
        .map(goals::checked_title)
        .transpose()?;
    let is_archived = params.is_archived;
    let record = daemon
        .leads
        .change(daemon, &before.id, move |record| {
            if let Some(title) = title {
                record.title = title;
            }
            if let Some(is_archived) = is_archived {
                record.is_archived = is_archived;
            }
            Ok(())
        })
        .await?;
    if params.is_archived == Some(true)
        && let Some(slot) = daemon.leads.slot(&record.id)
    {
        slot.send(super::Command::Archive);
    }
    tracing::info!(
        goal = record.id,
        is_archived = record.is_archived,
        "changed a goal"
    );
    Ok(daemon.leads.view(daemon, &record).await)
}
