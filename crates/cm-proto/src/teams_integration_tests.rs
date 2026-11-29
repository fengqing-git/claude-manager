use jiff::Timestamp;
use pretty_assertions::assert_eq;
use serde_json::json;

use super::*;
use crate::{TeamCheckOutcome, TeamCheckWhen, TeamHistoryEntry};

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(second).unwrap()
}

fn item(state: TeamMergeState) -> TeamMergeItem {
    TeamMergeItem {
        job: "t0001".into(),
        state,
        commit: "a".repeat(40),
        queued_at: at(10),
        at: at(20),
        conflict_files: Vec::new(),
        integration_job: None,
        rounds: 0,
        merge_commit: None,
        note: None,
    }
}

#[test]
fn integration_branches_live_under_cm_goal() {
    assert_eq!(integration_branch("oab12c"), "cm/goal/oab12c");
    assert!(integration_branch("oab12c").starts_with(INTEGRATION_BRANCH_PREFIX));
}

#[test]
fn only_merged_items_are_off_the_queue_and_only_stops_block_it() {
    use TeamMergeState as State;
    for state in [
        State::Queued,
        State::Merging,
        State::Checking,
        State::Conflict,
        State::CheckFailed,
        State::Failed,
    ] {
        assert!(state.is_pending(), "{state:?}");
    }
    assert!(!State::Merged.is_pending());
    let blocking: Vec<_> = [
        State::Queued,
        State::Merging,
        State::Checking,
        State::Merged,
        State::Conflict,
        State::CheckFailed,
        State::Failed,
    ]
    .into_iter()
    .filter(|state| state.is_blocking())
    .collect();
    assert_eq!(blocking, [State::Conflict, State::CheckFailed]);
}

/// Empty fields stay off the wire, so an older app reads a fresh integration as it is.
#[test]
fn an_integration_leaves_out_what_it_has_not_got() {
    let integration = TeamIntegration {
        team: "gaaaaa".into(),
        goal: "oaaaaa".into(),
        repository: "/repo".into(),
        branch: integration_branch("oaaaaa"),
        base: "b".repeat(40),
        head: None,
        work_branch: Some("main".into()),
        synced: None,
        worktree: None,
        state: TeamIntegrationState::Idle,
        problem: None,
        note: None,
        items: vec![item(TeamMergeState::Queued)],
        last_check: None,
        final_rounds: 0,
        landed: None,
        created_at: at(1),
        updated_at: at(2),
    };
    let value = serde_json::to_value(&integration).unwrap();
    assert_eq!(
        value,
        json!({
            "team": "gaaaaa",
            "goal": "oaaaaa",
            "repository": "/repo",
            "branch": "cm/goal/oaaaaa",
            "base": "b".repeat(40),
            "workBranch": "main",
            "state": "idle",
            "items": [{
                "job": "t0001",
                "state": "queued",
                "commit": "a".repeat(40),
                "queuedAt": "1970-01-01T00:00:10Z",
                "at": "1970-01-01T00:00:20Z",
            }],
            "createdAt": "1970-01-01T00:00:01Z",
            "updatedAt": "1970-01-01T00:00:02Z",
        })
    );
    let back: TeamIntegration = serde_json::from_value(value).unwrap();
    assert_eq!(back, integration);
}

#[test]
fn a_conflict_and_its_checks_round_trip() {
    let integration = TeamIntegration {
        team: "gaaaaa".into(),
        goal: "oaaaaa".into(),
        repository: "/repo".into(),
        branch: integration_branch("oaaaaa"),
        base: "b".repeat(40),
        head: Some("c".repeat(40)),
        work_branch: None,
        synced: Some("b".repeat(40)),
        worktree: Some("/repo/.claude/worktrees/cm-goal-oaaaaa".into()),
        state: TeamIntegrationState::Conflict,
        problem: Some(TeamIntegrationProblem::SyncConflict),
        note: Some("src/a.rs".into()),
        items: vec![TeamMergeItem {
            conflict_files: vec!["src/a.rs".into()],
            integration_job: Some("t0002".into()),
            rounds: 1,
            ..item(TeamMergeState::Conflict)
        }],
        last_check: Some(TeamIntegrationCheck {
            when: TeamCheckWhen::Final,
            commit: "c".repeat(40),
            outcome: TeamCheckOutcome::Failed,
            results: vec![TeamCheckResult {
                id: "e2e".into(),
                outcome: TeamCheckOutcome::Failed,
                exit_code: Some(1),
                output: "boom".into(),
                started_at: at(30),
                ended_at: at(40),
            }],
            job: None,
            at: at(40),
        }),
        final_rounds: 1,
        landed: Some(TeamLanding {
            into: "main".into(),
            commit: "c".repeat(40),
            is_fast_forward: true,
            at: at(50),
        }),
        created_at: at(1),
        updated_at: at(50),
    };
    let value = serde_json::to_value(&integration).unwrap();
    assert_eq!(value["state"], "conflict");
    assert_eq!(value["problem"], "sync_conflict");
    assert_eq!(value["items"][0]["state"], "conflict");
    assert_eq!(value["items"][0]["integrationJob"], "t0002");
    assert_eq!(value["items"][0]["conflictFiles"][0], "src/a.rs");
    assert_eq!(value["lastCheck"]["when"], "final");
    assert_eq!(value["lastCheck"]["results"][0]["exitCode"], 1);
    assert_eq!(value["finalRounds"], 1);
    assert_eq!(value["landed"]["isFastForward"], true);
    let back: TeamIntegration = serde_json::from_value(value).unwrap();
    assert_eq!(back, integration);
}

#[test]
fn landing_names_the_goal_and_repository_only() {
    let land: LandTeamGoal =
        serde_json::from_value(json!({"goal": "oaaaaa", "repository": "/repo"})).unwrap();
    assert_eq!(land.goal, "oaaaaa");
    assert!(
        serde_json::from_value::<LandTeamGoal>(
            json!({"goal": "oaaaaa", "repository": "/repo", "push": true})
        )
        .is_err(),
        "nothing else, pushing least of all"
    );
}

#[test]
fn a_merge_history_entry_is_kind_merge() {
    let entry = TeamHistoryEntry::Merge(TeamMergeRecord {
        outcome: TeamMergeState::Conflict,
        branch: integration_branch("oaaaaa"),
        commit: "a".repeat(40),
        merge_commit: None,
        conflict_files: vec!["src/a.rs".into()],
        integration_job: Some("t0002".into()),
        note: None,
        at: at(5),
    });
    let value = serde_json::to_value(&entry).unwrap();
    assert_eq!(value["kind"], "merge");
    assert_eq!(value["outcome"], "conflict");
    assert_eq!(value["integrationJob"], "t0002");
    let back: TeamHistoryEntry = serde_json::from_value(value).unwrap();
    assert_eq!(back, entry);
}

#[test]
fn an_integration_task_says_what_it_brings_in() {
    let integrates = TeamIntegrates {
        job: "t0001".into(),
        commit: "a".repeat(40),
        cause: TeamIntegrateCause::CheckFailed,
        round: 2,
    };
    let value = serde_json::to_value(&integrates).unwrap();
    assert_eq!(value["cause"], "check_failed");
    assert_eq!(
        serde_json::from_value::<TeamIntegrates>(value).unwrap(),
        integrates
    );
}
