//! `teams.integrations`, `teams.landGoal` and `teams.retryMerge`: each goal's integration branch
//! and its merge queue (`docs/team-dispatch.md`〈整合分支與合併佇列〉), and the `teams.integration`
//! event. The queue itself runs in `crate::team::integration` (part A2); this file reads what it
//! keeps and turns it into protocol types.

use cm_proto::{
    ApiError, Event, LandTeamGoal, TeamIntegration, TeamJob, TeamJobTarget, TeamMergeItem,
    TeamTarget,
};
use cm_store::{TeamIntegrationRecord, TeamMergeItemRecord};

use super::convert::from_word;
use super::validate;
use crate::daemon::Daemon;
use crate::events::EventBus;
use crate::store_handle::StoreHandle;

/// Each goal's integration branch in the team, oldest first, with its queue.
pub(crate) async fn integrations(
    daemon: &Daemon,
    params: TeamTarget,
) -> Result<Vec<TeamIntegration>, ApiError> {
    validate::team_id(&params.team)?;
    if daemon.teams.get(&params.team).is_none() {
        return Err(super::team_not_found(&params.team));
    }
    read(&daemon.store, &params.team).await
}

/// The team's integration branches as the store keeps them; one this daemon cannot read is left
/// out (and logged).
pub(crate) async fn read(
    store: &StoreHandle,
    team: &str,
) -> Result<Vec<TeamIntegration>, ApiError> {
    let team = team.to_owned();
    let read = store
        .call(move |store| {
            let records = store.team_integrations(&team)?;
            let mut read = Vec::with_capacity(records.len());
            for record in records {
                let items = store.team_merge_items(&record.goal, &record.repository)?;
                read.push((record, items));
            }
            Ok(read)
        })
        .await?;
    Ok(read
        .into_iter()
        .filter_map(|(record, items)| integration_view(record, items))
        .collect())
}

/// `teams.landGoal`: the person merges a goal's integration branch into its folder's branch
/// (`docs/team-dispatch.md`〈合到工作分支〉).
pub(crate) async fn land_goal(
    daemon: &Daemon,
    params: LandTeamGoal,
) -> Result<TeamIntegration, ApiError> {
    if !cm_proto::is_goal_id(&params.goal) {
        return Err(ApiError::invalid_request("not a goal id").with_param("field", "goal"));
    }
    daemon
        .team
        .land_goal(&params.goal, &params.repository)
        .await
}

/// `teams.retryMerge`: the person tries a stopped or failed merge again.
pub(crate) async fn retry_merge(
    daemon: &Daemon,
    params: TeamJobTarget,
) -> Result<TeamJob, ApiError> {
    daemon.team.retry_merge(&params.job).await
}

/// Tells every client how an integration branch stands now.
pub(crate) fn announce(events: &EventBus, integration: TeamIntegration) {
    events.publish(Event::TeamsIntegration(Box::new(integration)));
}

/// An integration branch as the protocol says it; `None` when what is kept is not a state,
/// problem or body this daemon knows.
pub(crate) fn integration_view(
    record: TeamIntegrationRecord,
    items: Vec<TeamMergeItemRecord>,
) -> Option<TeamIntegration> {
    let Some(state) = from_word(&record.state) else {
        tracing::warn!(goal = %record.goal, "an integration branch's state is not one this daemon knows");
        return None;
    };
    Some(TeamIntegration {
        team: record.team,
        goal: record.goal,
        repository: record.repository,
        branch: record.branch,
        base: record.base,
        head: record.head,
        work_branch: record.work_branch,
        synced: record.synced,
        worktree: record.worktree,
        state,
        problem: record.problem.as_deref().and_then(from_word),
        note: record.note,
        items: items.into_iter().filter_map(item_view).collect(),
        last_check: record
            .last_check
            .as_deref()
            .and_then(|text| serde_json::from_str(text).ok()),
        final_rounds: record.final_rounds,
        landed: record
            .landed
            .as_deref()
            .and_then(|text| serde_json::from_str(text).ok()),
        created_at: record.created_at,
        updated_at: record.updated_at,
    })
}

/// A merge item as the protocol says it; `None` with a state this daemon does not know.
pub(crate) fn item_view(record: TeamMergeItemRecord) -> Option<TeamMergeItem> {
    Some(TeamMergeItem {
        state: from_word(&record.state)?,
        job: record.job,
        commit: record.commit,
        queued_at: record.queued_at,
        at: record.at,
        conflict_files: record.conflict_files,
        integration_job: record.integration_job,
        rounds: record.rounds,
        merge_commit: record.merge_commit,
        note: record.note,
    })
}

/// What the store keeps of an integration branch (its items apart).
pub(crate) fn stored_integration(integration: &TeamIntegration) -> TeamIntegrationRecord {
    TeamIntegrationRecord {
        team: integration.team.clone(),
        goal: integration.goal.clone(),
        repository: integration.repository.clone(),
        branch: integration.branch.clone(),
        base: integration.base.clone(),
        head: integration.head.clone(),
        work_branch: integration.work_branch.clone(),
        synced: integration.synced.clone(),
        worktree: integration.worktree.clone(),
        state: super::convert::word(&integration.state),
        problem: integration.problem.as_ref().map(super::convert::word),
        note: integration.note.clone(),
        last_check: integration
            .last_check
            .as_ref()
            .and_then(|check| serde_json::to_string(check).ok()),
        final_rounds: integration.final_rounds,
        landed: integration
            .landed
            .as_ref()
            .and_then(|landed| serde_json::to_string(landed).ok()),
        created_at: integration.created_at,
        updated_at: integration.updated_at,
    }
}

/// What the store keeps of a merge item.
pub(crate) fn stored_item(
    goal: &str,
    repository: &str,
    item: &TeamMergeItem,
) -> TeamMergeItemRecord {
    TeamMergeItemRecord {
        job: item.job.clone(),
        goal: goal.to_owned(),
        repository: repository.to_owned(),
        state: super::convert::word(&item.state),
        commit: item.commit.clone(),
        queued_at: item.queued_at,
        at: item.at,
        conflict_files: item.conflict_files.clone(),
        integration_job: item.integration_job.clone(),
        rounds: item.rounds,
        merge_commit: item.merge_commit.clone(),
        note: item.note.clone(),
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::{
        TeamCheckOutcome, TeamCheckWhen, TeamIntegrationCheck, TeamIntegrationProblem,
        TeamIntegrationState, TeamLanding, TeamMergeState, integration_branch,
    };
    use jiff::Timestamp;
    use pretty_assertions::assert_eq;

    use super::*;

    fn integration() -> TeamIntegration {
        TeamIntegration {
            team: "gaaaaa".into(),
            goal: "oaaaaa".into(),
            repository: "/repo".into(),
            branch: integration_branch("oaaaaa"),
            base: "b".repeat(40),
            head: Some("c".repeat(40)),
            work_branch: Some("main".into()),
            synced: None,
            worktree: None,
            state: TeamIntegrationState::Failed,
            problem: Some(TeamIntegrationProblem::GitFailed),
            note: Some("git is too old".into()),
            items: vec![TeamMergeItem {
                job: "t0001".into(),
                state: TeamMergeState::CheckFailed,
                commit: "a".repeat(40),
                queued_at: Timestamp::from_second(5).unwrap(),
                at: Timestamp::from_second(6).unwrap(),
                conflict_files: vec!["src/a.rs".into()],
                integration_job: Some("t0002".into()),
                rounds: 2,
                merge_commit: None,
                note: None,
            }],
            last_check: Some(TeamIntegrationCheck {
                when: TeamCheckWhen::Merge,
                commit: "d".repeat(40),
                outcome: TeamCheckOutcome::Failed,
                results: Vec::new(),
                job: Some("t0001".into()),
                at: Timestamp::from_second(7).unwrap(),
            }),
            final_rounds: 2,
            landed: Some(TeamLanding {
                into: "main".into(),
                commit: "c".repeat(40),
                is_fast_forward: false,
                at: Timestamp::from_second(8).unwrap(),
            }),
            created_at: Timestamp::from_second(1).unwrap(),
            updated_at: Timestamp::from_second(9).unwrap(),
        }
    }

    #[test]
    fn an_integration_goes_through_the_store_and_back_unchanged() {
        let integration = integration();
        let record = stored_integration(&integration);
        assert_eq!(record.state, "failed");
        assert_eq!(record.problem.as_deref(), Some("git_failed"));
        let items = integration
            .items
            .iter()
            .map(|item| stored_item("oaaaaa", "/repo", item))
            .collect::<Vec<_>>();
        assert_eq!(items[0].state, "check_failed");
        assert_eq!(integration_view(record, items), Some(integration));
    }

    #[test]
    fn what_this_daemon_cannot_read_is_left_out() {
        let mut record = stored_integration(&integration());
        let mut item = stored_item("oaaaaa", "/repo", &integration().items[0]);
        item.state = "skipped".into();
        let read = integration_view(record.clone(), vec![item]).unwrap();
        assert!(read.items.is_empty());
        record.last_check = Some("not json".into());
        assert_eq!(
            integration_view(record.clone(), Vec::new())
                .unwrap()
                .last_check,
            None
        );
        record.state = "lost".into();
        assert_eq!(integration_view(record, Vec::new()), None);
    }
}
