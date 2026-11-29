//! A team's side of automatic dispatch (`docs/team-dispatch.md`): its policy, the kinds its
//! roles cover, and its suggestion cards. `teams.setDispatchPolicy`, `teams.setRoleKinds`,
//! `teams.suggestions` and `teams.actOnSuggestion`; [`suggest`] makes a card for the router and
//! [`settle`] takes off the cards the tasks it routed elsewhere.

#[path = "dispatch_apply.rs"]
mod apply;
#[cfg(test)]
#[path = "dispatch_tests.rs"]
mod tests;

use std::collections::{HashMap, HashSet};

use cm_proto::{
    ActOnTeamSuggestion, ApiError, ErrorCode, Event, LEAD_ROLE, MAX_LEAD_SELF_MINUTES,
    MAX_SUGGESTION_JOBS, MAX_TEAM_RUNNING, SetTeamDispatchPolicy, SetTeamRoleKinds, Team,
    TeamFallbackStep, TeamPlacement, TeamSuggestion, TeamSuggestionAction, TeamSuggestionState,
    TeamTarget, WorkKind, is_suggestion_id,
};
use cm_store::TeamSuggestionRecord;
use jiff::{SignedDuration, Timestamp};

use super::{convert, handlers, validate};
use crate::daemon::Daemon;
use crate::events::EventBus;
use crate::store_handle::StoreHandle;

/// How long decided suggestions stay listed.
const DECIDED_SHOWN: SignedDuration = SignedDuration::from_hours(7 * 24);

fn invalid(field: &str, reason: &str, message: impl Into<String>) -> ApiError {
    ApiError::invalid_request(message)
        .with_param("field", field)
        .with_param("reason", reason)
}

/// Kinds a role covers or a worker is strong at: each at most once.
pub(crate) fn check_kinds(field: &str, kinds: &[WorkKind]) -> Result<(), ApiError> {
    let unique: HashSet<&WorkKind> = kinds.iter().collect();
    if unique.len() == kinds.len() {
        Ok(())
    } else {
        Err(invalid(
            field,
            "repeated",
            format!("{field} names a kind twice"),
        ))
    }
}

pub(crate) async fn set_dispatch_policy(
    daemon: &Daemon,
    params: SetTeamDispatchPolicy,
) -> Result<Team, ApiError> {
    validate::team_id(&params.team)?;
    if let Some(minutes) = params.lead_max_minutes
        && !(1..=MAX_LEAD_SELF_MINUTES).contains(&minutes)
    {
        return Err(invalid(
            "leadMaxMinutes",
            "out_of_range",
            format!("leadMaxMinutes is 1 to {MAX_LEAD_SELF_MINUTES}"),
        )
        .with_param("limit", MAX_LEAD_SELF_MINUTES));
    }
    if let Some(cap) = params.max_running
        && cap > MAX_TEAM_RUNNING
    {
        return Err(invalid(
            "maxRunning",
            "out_of_range",
            format!("maxRunning is 0 (no cap) to {MAX_TEAM_RUNNING}"),
        )
        .with_param("limit", MAX_TEAM_RUNNING));
    }
    super::budgets::check(&params)?;
    let team = daemon
        .teams
        .change(&params.team, move |record| {
            let mut policy = convert::dispatch_view(&record.dispatch);
            if let Some(cost) = params.cost {
                policy.cost = cost;
            }
            if let Some(allow) = params.allow_borrowing {
                policy.allow_borrowing = allow;
            }
            if let Some(review) = params.cross_review {
                policy.cross_review = review;
            }
            if let Some(allow) = params.lead_does_small {
                policy.lead_does_small = allow;
            }
            if let Some(minutes) = params.lead_max_minutes {
                policy.lead_max_minutes = minutes;
            }
            if let Some(cap) = params.max_running {
                policy.max_running = (cap > 0).then_some(cap);
            }
            super::budgets::apply(&mut policy, params.daily_run_hours, params.goal_max_tasks);
            record.dispatch = convert::stored_dispatch(&policy);
            Ok(())
        })
        .await?;
    tracing::info!(team = %team.id, "changed a team's dispatch policy");
    Ok(team)
}

pub(crate) async fn set_role_kinds(
    daemon: &Daemon,
    params: SetTeamRoleKinds,
) -> Result<Team, ApiError> {
    validate::team_id(&params.team)?;
    validate::role_id(&params.role)?;
    if params.role == LEAD_ROLE {
        return Err(invalid(
            "role",
            "lead_role",
            "監工 runs the main conversations and covers no kinds",
        ));
    }
    if let Some(kinds) = &params.kinds {
        check_kinds("kinds", kinds)?;
    }
    let stored = convert::stored_kinds(params.kinds.as_deref());
    let role = params.role.clone();
    daemon
        .teams
        .change(&params.team, move |record| {
            let found = record
                .roles
                .iter_mut()
                .find(|found| found.id == role)
                .ok_or_else(|| ApiError::not_found("role", &role))?;
            found.kinds = stored;
            Ok(())
        })
        .await
}

pub(crate) async fn suggestions(
    daemon: &Daemon,
    params: TeamTarget,
) -> Result<Vec<TeamSuggestion>, ApiError> {
    validate::team_id(&params.team)?;
    listed(&daemon.store, &params.team).await
}

/// Applies an open suggestion (its action first: see `dispatch_apply.rs`), or dismisses it.
pub(crate) async fn act_on_suggestion(
    daemon: &Daemon,
    params: ActOnTeamSuggestion,
) -> Result<TeamSuggestion, ApiError> {
    if !is_suggestion_id(&params.suggestion) {
        return Err(invalid("suggestion", "invalid", "not a suggestion id"));
    }
    if params.apply {
        return apply::apply(daemon, &params.suggestion).await;
    }
    dismissed(&daemon.store, &daemon.events, &params.suggestion).await
}

/// Records the open card `id` dismissed, its tasks waiting on, and tells everyone.
async fn dismissed(
    store: &StoreHandle,
    events: &EventBus,
    id: &str,
) -> Result<TeamSuggestion, ApiError> {
    let _suggesting = SUGGESTING.lock().await;
    let wanted = id.to_owned();
    let decided = store
        .call(move |store| {
            if store.team_suggestion(&wanted)?.is_none() {
                return Ok(None);
            }
            store
                .decide_team_suggestion(&wanted, "dismissed", Timestamp::now())
                .map(Some)
        })
        .await?;
    let record = match decided {
        None => return Err(ApiError::not_found("suggestion", id)),
        Some(None) => return Err(already_decided(id)),
        Some(Some(record)) => record,
    };
    let suggestion =
        view(&record).ok_or_else(|| ApiError::internal("the suggestion could not be read"))?;
    events.publish(Event::TeamsSuggestion(Box::new(suggestion.clone())));
    Ok(suggestion)
}

/// The card `id` was decided already (applied, dismissed or obsolete): nothing more to do.
fn already_decided(id: &str) -> ApiError {
    ApiError::new(
        ErrorCode::Conflict,
        "this card was already decided, here or in another window",
    )
    .with_param("reason", "decided")
    .with_param("suggestion", id)
}

/// The card `id` as it stands, if there is one this daemon can read.
pub(crate) async fn card(store: &StoreHandle, id: &str) -> Option<TeamSuggestion> {
    let wanted = id.to_owned();
    match store
        .call(move |store| store.team_suggestion(&wanted))
        .await
    {
        Ok(record) => record.as_ref().and_then(view),
        Err(error) => {
            tracing::warn!(suggestion = id, code = %error.code, "could not read a suggestion");
            None
        }
    }
}

/// Held while a suggestion card is made, applied or settled, so two of them never race (two
/// goals' 監工 handing out at once, or applying one while the router settles the cards).
pub(crate) static SUGGESTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Makes a suggestion card for `jobs` of `team` (the router's fallback step 5), or adds them
/// to the card of the same goal and action that is open, or that the person dismissed in the
/// last 7 days (which stays dismissed: the router never asks again what was declined), and
/// tells everyone. A card is about its action: tasks of another kind joining it leave it
/// without a kind. Takes [`SUGGESTING`]; callers must not hold it.
pub(crate) async fn suggest(
    store: &StoreHandle,
    events: &EventBus,
    team: &str,
    goal: Option<String>,
    kind: Option<WorkKind>,
    jobs: Vec<String>,
    action: TeamSuggestionAction,
) -> Result<TeamSuggestion, ApiError> {
    let _suggesting = SUGGESTING.lock().await;
    let known = listed(store, team).await?;
    let mut suggestion = match known.into_iter().find(|suggestion| {
        matches!(
            suggestion.state,
            TeamSuggestionState::Open | TeamSuggestionState::Dismissed
        ) && suggestion.goal == goal
            && suggestion.action == action
    }) {
        Some(mut found) => {
            if found.kind != kind {
                found.kind = None;
            }
            for job in jobs {
                if !found.jobs.contains(&job) {
                    found.jobs.push(job);
                }
            }
            found
        }
        None => {
            let id = store
                .call(|store| {
                    Ok(handlers::short_id(b's', |id| {
                        !matches!(store.team_suggestion(id), Ok(None))
                    }))
                })
                .await??;
            TeamSuggestion {
                id,
                team: team.to_owned(),
                goal,
                kind,
                jobs,
                action,
                state: TeamSuggestionState::Open,
                created_at: Timestamp::now(),
                decided_at: None,
            }
        }
    };
    suggestion.jobs.truncate(MAX_SUGGESTION_JOBS);
    let record = record_of(&suggestion)?;
    store
        .call(move |store| store.save_team_suggestion(&record))
        .await?;
    events.publish(Event::TeamsSuggestion(Box::new(suggestion.clone())));
    Ok(suggestion)
}

/// Takes `jobs` (placed, cancelled, deleted, or routed to another card since) off every open
/// card but the one their placement names now, and marks the cards left without jobs obsolete.
/// It reads the tasks' placements and states from the store: callers save the tasks and keep
/// their placement (`Team::keep_dispatch`) first. A task deleted (its placement went with it)
/// or that finished, failed or was cancelled waits on no card. Takes [`SUGGESTING`]; callers
/// must not hold it. The router calls it after every reroute.
pub(crate) async fn settle(
    store: &StoreHandle,
    events: &EventBus,
    team: &str,
    jobs: &[String],
) -> Result<(), ApiError> {
    if jobs.is_empty() {
        return Ok(());
    }
    let _suggesting = SUGGESTING.lock().await;
    let kept = {
        let jobs = jobs.to_vec();
        store
            .call(move |store| {
                let over: HashSet<String> = store
                    .team_job_states(&jobs)?
                    .into_iter()
                    .filter(|(_, state)| matches!(state.as_str(), "done" | "failed" | "cancelled"))
                    .map(|(job, _)| job)
                    .collect();
                let mut kept: HashMap<String, Option<String>> = HashMap::new();
                for job in jobs {
                    // A deleted task's placement goes with it.
                    let card = if over.contains(&job) {
                        None
                    } else {
                        store
                            .team_job_dispatch(&job)?
                            .and_then(|row| row.placement)
                            .and_then(|text| serde_json::from_str::<TeamPlacement>(&text).ok())
                            .filter(|placement| placement.step == TeamFallbackStep::NeedsOwner)
                            .and_then(|placement| placement.suggestion)
                    };
                    kept.insert(job, card);
                }
                Ok(kept)
            })
            .await?
    };
    let now = Timestamp::now();
    for mut card in listed(store, team).await? {
        if card.state != TeamSuggestionState::Open {
            continue;
        }
        let before = card.jobs.len();
        card.jobs.retain(|job| {
            kept.get(job)
                .is_none_or(|keeps| keeps.as_deref() == Some(card.id.as_str()))
        });
        if card.jobs.len() == before {
            continue;
        }
        let record = record_of(&card)?;
        let id = card.id.clone();
        let is_obsolete = card.jobs.is_empty();
        let decided = store
            .call(move |store| {
                store.save_team_suggestion(&record)?;
                if is_obsolete {
                    store.decide_team_suggestion(&id, "obsolete", now)?;
                }
                Ok(())
            })
            .await;
        if let Err(error) = decided {
            tracing::warn!(team, code = %error.code, "could not settle a suggestion");
            continue;
        }
        if is_obsolete {
            card.state = TeamSuggestionState::Obsolete;
            card.decided_at = Some(now);
        }
        events.publish(Event::TeamsSuggestion(Box::new(card)));
    }
    Ok(())
}

/// The team's open suggestions and those decided in the last 7 days.
async fn listed(store: &StoreHandle, team: &str) -> Result<Vec<TeamSuggestion>, ApiError> {
    let team = team.to_owned();
    let since = Timestamp::now()
        .checked_sub(DECIDED_SHOWN)
        .unwrap_or(Timestamp::MIN);
    let records = store
        .call(move |store| store.team_suggestions(&team, since))
        .await?;
    Ok(records.iter().filter_map(view).collect())
}

fn record_of(suggestion: &TeamSuggestion) -> Result<TeamSuggestionRecord, ApiError> {
    Ok(TeamSuggestionRecord {
        id: suggestion.id.clone(),
        team: suggestion.team.clone(),
        goal: suggestion.goal.clone(),
        body: serde_json::to_string(suggestion)
            .map_err(|_| ApiError::internal("the suggestion could not be kept"))?,
        state: convert::word(&suggestion.state),
        created_at: suggestion.created_at,
        decided_at: suggestion.decided_at,
    })
}

/// The stored card with its state and decision time from the columns; `None` for a body this
/// daemon cannot read.
fn view(record: &TeamSuggestionRecord) -> Option<TeamSuggestion> {
    let mut suggestion: TeamSuggestion = match serde_json::from_str(&record.body) {
        Ok(suggestion) => suggestion,
        Err(_) => {
            tracing::warn!(
                suggestion = record.id,
                "left out a suggestion this version cannot read"
            );
            return None;
        }
    };
    suggestion.state = convert::from_word(&record.state)?;
    suggestion.decided_at = record.decided_at;
    Some(suggestion)
}
