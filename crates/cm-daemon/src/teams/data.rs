//! What the scheduler and 監工 keep about teams, on the store handle they hold: handoff packs,
//! the activity feed, paused members, task numbers, the team memory 監工 writes, and each
//! team's checks. Every function checks what it keeps and answers protocol types.
#![allow(
    dead_code,
    reason = "read by the scheduler and 監工, parts B and C of docs/role-teams.md"
)]

use cm_proto::{
    ApiError, ErrorCode, Event, MAX_ACTIVITY_PAGE, MAX_TEAM_MEMORY_BYTES, Team, TeamActivity,
    TeamActivityBatch, TeamActivityPage, TeamHandoff, TeamMemberRef, TeamMemory, TeamMemoryAuthor,
    TeamsProject, TeamsReviewPolicy,
};
use cm_store::{TeamActivityRecord, TeamHandoffRecord};
use jiff::Timestamp;

use super::convert::{self, Idle};
use super::secrets;
use crate::events::EventBus;
use crate::store_handle::StoreHandle;

/// Activity lines a page holds when the caller does not say.
pub(crate) const DEFAULT_ACTIVITY_PAGE: u32 = 50;
/// The largest handoff pack kept, as JSON.
pub(crate) const MAX_HANDOFF_BYTES: usize = 64 * 1024;

/// Every team straight from the store, nothing running: for code without [`super::Teams`].
pub(crate) async fn list(store: &StoreHandle) -> Result<Vec<Team>, ApiError> {
    let records = store.call(|store| store.list_teams()).await?;
    Ok(records
        .iter()
        .map(|record| convert::team_view(record, &Idle))
        .collect())
}

pub(crate) async fn memory(store: &StoreHandle, team: &str) -> Result<TeamMemory, ApiError> {
    let id = team.to_owned();
    let record = store.call(move |store| store.team_memory(&id)).await?;
    Ok(convert::memory_view(record))
}

/// Replaces a team's memory while it is still at `revision`: `conflict` when it is not,
/// `invalid_request` with `reason: secret` and `line` when a line looks like a secret, or
/// `reason: too_large` past [`MAX_TEAM_MEMORY_BYTES`]. Announced as `teams.memory`.
pub(crate) async fn write_memory(
    store: &StoreHandle,
    events: &EventBus,
    team: &str,
    text: String,
    revision: u32,
    author: TeamMemoryAuthor,
) -> Result<TeamMemory, ApiError> {
    if text.len() > MAX_TEAM_MEMORY_BYTES {
        return Err(ApiError::invalid_request(format!(
            "the team memory is longer than {} KiB",
            MAX_TEAM_MEMORY_BYTES / 1024
        ))
        .with_param("reason", "too_large")
        .with_param("limit", MAX_TEAM_MEMORY_BYTES));
    }
    if text.contains('\0') {
        return Err(ApiError::invalid_request(
            "the team memory is not valid text",
        ));
    }
    if let Some(line) = secrets::secret_line(&text) {
        return Err(ApiError::invalid_request(format!(
            "line {line} looks like a key, token or password; team memory never keeps secrets"
        ))
        .with_param("reason", "secret")
        .with_param("line", line));
    }
    let id = team.to_owned();
    let author_name = convert::author_name(author);
    let saved = store
        .call(move |store| {
            store.set_team_memory(&id, &text, revision, author_name, Timestamp::now())
        })
        .await?
        .ok_or_else(|| {
            ApiError::new(
                ErrorCode::Conflict,
                "the team memory changed since it was read",
            )
            .with_param("revision", revision)
        })?;
    let memory = convert::memory_view(saved);
    tracing::info!(
        team,
        revision = memory.revision,
        by = author_name,
        "changed a team's memory"
    );
    events.publish(Event::TeamsMemory(Box::new(memory.clone())));
    Ok(memory)
}

pub(crate) async fn handoff(
    store: &StoreHandle,
    job: &str,
) -> Result<Option<TeamHandoff>, ApiError> {
    let id = job.to_owned();
    let record = store.call(move |store| store.team_handoff(&id)).await?;
    Ok(record.and_then(
        |record| match serde_json::from_str::<TeamHandoff>(&record.body) {
            Ok(mut handoff) => {
                handoff.revision = record.revision;
                Some(handoff)
            }
            Err(error) => {
                tracing::warn!(job, %error, "a stored handoff pack can't be read; it is ignored");
                None
            }
        },
    ))
}

/// Keeps a pack as it is (its `revision` is the caller's); `invalid_request` past
/// [`MAX_HANDOFF_BYTES`]. Secrets are the caller's to leave out ([`secrets::without_secrets`]).
pub(crate) async fn save_handoff(
    store: &StoreHandle,
    handoff: &TeamHandoff,
) -> Result<(), ApiError> {
    let body = serde_json::to_string(handoff)
        .map_err(|_| ApiError::internal("the handoff pack could not be written"))?;
    if body.len() > MAX_HANDOFF_BYTES {
        return Err(
            ApiError::invalid_request("the handoff pack is larger than 64 KiB")
                .with_param("reason", "too_large"),
        );
    }
    let record = TeamHandoffRecord {
        job: handoff.job.clone(),
        body,
        revision: handoff.revision,
        updated_at: handoff.updated_at.unwrap_or_else(Timestamp::now),
    };
    store
        .call(move |store| store.save_team_handoff(&record))
        .await
}

/// Adds lines to a team's feed (their `seq` is ignored: the store numbers them) and announces
/// them as `teams.activity`. Returns them as kept, oldest first.
pub(crate) async fn append_activity(
    store: &StoreHandle,
    events: &EventBus,
    team: &str,
    entries: Vec<TeamActivity>,
) -> Result<Vec<TeamActivity>, ApiError> {
    if entries.is_empty() {
        return Ok(Vec::new());
    }
    let mut bodies = Vec::with_capacity(entries.len());
    for entry in &entries {
        let body = serde_json::to_string(entry)
            .map_err(|_| ApiError::internal("an activity line could not be written"))?;
        bodies.push((entry.at, body));
    }
    let id = team.to_owned();
    let records = store
        .call(move |store| store.append_team_activity(&id, &bodies))
        .await?;
    let added: Vec<TeamActivity> = records.into_iter().filter_map(activity_of).collect();
    events.publish(Event::TeamsActivity(Box::new(TeamActivityBatch {
        team: team.to_owned(),
        entries: added.clone(),
    })));
    Ok(added)
}

/// The newest `limit` lines (default [`DEFAULT_ACTIVITY_PAGE`], at most [`MAX_ACTIVITY_PAGE`])
/// before `before`, oldest first.
pub(crate) async fn activity_page(
    store: &StoreHandle,
    team: &str,
    before: Option<u64>,
    limit: Option<u32>,
) -> Result<TeamActivityPage, ApiError> {
    let limit = limit
        .unwrap_or(DEFAULT_ACTIVITY_PAGE)
        .clamp(1, MAX_ACTIVITY_PAGE);
    let id = team.to_owned();
    let (records, has_earlier) = store
        .call(move |store| store.team_activity(&id, before, limit))
        .await?;
    Ok(TeamActivityPage {
        team: team.to_owned(),
        entries: records.into_iter().filter_map(activity_of).collect(),
        has_earlier,
    })
}

fn activity_of(record: TeamActivityRecord) -> Option<TeamActivity> {
    match serde_json::from_str::<TeamActivity>(&record.body) {
        Ok(mut entry) => {
            entry.seq = record.seq;
            entry.at = record.at;
            Some(entry)
        }
        Err(error) => {
            tracing::warn!(team = record.team, seq = record.seq, %error, "an activity line can't be read; it is left out");
            None
        }
    }
}

/// The members the person paused (暫停這位成員), in the order they were paused.
pub(crate) async fn holds(store: &StoreHandle) -> Result<Vec<TeamMemberRef>, ApiError> {
    let records = store.call(|store| store.team_worker_holds()).await?;
    Ok(records.iter().map(convert::member_ref).collect())
}

/// Pauses a member everywhere or lets it work again; whether that changed anything.
pub(crate) async fn set_hold(
    store: &StoreHandle,
    worker: &TeamMemberRef,
    is_held: bool,
) -> Result<bool, ApiError> {
    let record = convert::worker_record(worker);
    store
        .call(move |store| store.set_team_worker_hold(&record, is_held, Timestamp::now()))
        .await
}

/// Reserves `count` task numbers of a team; the first.
pub(crate) async fn take_task_numbers(
    store: &StoreHandle,
    team: &str,
    count: u32,
) -> Result<u32, ApiError> {
    let id = team.to_owned();
    store
        .call(move |store| store.take_team_task_numbers(&id, count))
        .await
}

/// The check of the team's project in `folder` (the repository, as tasks name it), if set.
pub(crate) async fn check(
    store: &StoreHandle,
    team: &str,
    folder: &str,
) -> Result<Option<TeamsProject>, ApiError> {
    let (id, folder) = (team.to_owned(), folder.to_owned());
    let record = store
        .call(move |store| store.teams_check(&id, &folder))
        .await?;
    Ok(record.map(super::checks::project_view))
}

pub(crate) async fn review_policy(
    store: &StoreHandle,
    team: &str,
) -> Result<TeamsReviewPolicy, ApiError> {
    let id = team.to_owned();
    let record = store
        .call(move |store| store.teams_review_policy(&id))
        .await?;
    Ok(super::checks::policy_view(team, record))
}
