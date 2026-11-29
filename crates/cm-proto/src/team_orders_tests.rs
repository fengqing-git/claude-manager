use serde_json::json;

use super::*;
use crate::team::{TeamJob, TeamSettings};

const LEADER: &str = "0193a1e8-75b0-7726-8dfa-918eff133249";

#[test]
fn tasks_from_before_work_orders_read_with_defaults() {
    let job: TeamJob = serde_json::from_value(json!({
        "id": "t1abc", "leader": LEADER, "helperName": "Demo1", "title": "Fix login",
        "state": "done", "branch": "cm/demo1/t1abc", "worktree": "/r/.claude/worktrees/x",
        "createdAt": "2026-11-17T10:00:00Z", "updatedAt": "2026-11-17T10:00:00Z"
    }))
    .unwrap();
    assert_eq!(job.number, 0);
    assert_eq!(job.priority, TeamPriority::Normal);
    assert!(job.eligibility.is_anyone());
    assert!(job.depends_on.is_empty());
    let value = serde_json::to_value(&job).unwrap();
    for absent in [
        "eligibility",
        "dependsOn",
        "waiting",
        "round",
        "reviewing",
        "base",
        "noteKind",
    ] {
        assert!(value.get(absent).is_none(), "{absent} is left out");
    }
    assert_eq!(value["priority"], "normal");
    assert_eq!(value["number"], 0);
}

#[test]
fn a_waiting_work_order_round_trips() {
    let job: TeamJob = serde_json::from_value(json!({
        "id": "t2abc", "leader": LEADER, "number": 12, "priority": "urgent",
        "rank": 1_790_000_000_000_000_i64,
        "eligibility": {"kinds": ["account", "codex"], "agents": ["a7k2x"]},
        "dependsOn": ["t1abc"], "waiting": {"reason": "dependencies", "jobs": ["t1abc"]},
        "folder": "/Users/me/app", "base": "HEAD", "round": 2,
        "helperName": "", "title": "Add sign-up", "state": "changes_requested",
        "branch": "", "worktree": "", "noteKind": "folder_not_shared",
        "createdAt": "2026-11-17T10:00:00Z", "updatedAt": "2026-11-17T10:00:00Z"
    }))
    .unwrap();
    assert_eq!(job.state, crate::TeamJobState::ChangesRequested);
    assert_eq!(job.note_kind, Some(crate::TeamNoteKind::FolderNotShared));
    assert_eq!(
        job.eligibility.kinds,
        [TeamWorkerKind::Account, TeamWorkerKind::Codex]
    );
    assert_eq!(
        job.waiting.as_ref().map(|waiting| waiting.reason),
        Some(TeamWaitReason::Dependencies)
    );
    let back: TeamJob = serde_json::from_value(serde_json::to_value(&job).unwrap()).unwrap();
    assert_eq!(back, job);
}

#[test]
fn priorities_order_urgent_first() {
    let mut priorities = [
        TeamPriority::Low,
        TeamPriority::Urgent,
        TeamPriority::Normal,
        TeamPriority::High,
    ];
    priorities.sort();
    assert_eq!(
        priorities,
        [
            TeamPriority::Urgent,
            TeamPriority::High,
            TeamPriority::Normal,
            TeamPriority::Low
        ]
    );
}

#[test]
fn new_tasks_take_only_what_they_need() {
    let created: CreateTeamTasks = serde_json::from_value(json!({
        "instance": "Demo", "folder": "/Users/me/app",
        "tasks": [
            {"title": "One", "task": "Do one"},
            {"title": "Two", "task": "Do two", "priority": "high", "dependsOn": ["#1"],
             "eligibility": {"accounts": [LEADER]}, "criteria": "Tests pass", "timeoutMinutes": 90}
        ]
    }))
    .unwrap();
    assert_eq!(created.tasks[0].priority, None);
    assert_eq!(created.tasks[1].depends_on, ["#1"]);
    assert_eq!(created.tasks[1].timeout_minutes, Some(90));
    assert!(
        serde_json::from_value::<TeamNewTask>(json!({"title": "x", "task": "y", "extra": 1}))
            .is_err(),
        "unknown fields are refused"
    );
}

#[test]
fn history_entries_are_tagged_by_kind() {
    let history = TeamJobHistory {
        job: "t2abc".into(),
        number: 12,
        task: "Add sign-up".into(),
        criteria: Some("Tests pass".into()),
        entries: vec![
            TeamHistoryEntry::Created(TeamCreated {
                lead: None,
                by: TeamSpeaker::Leader,
                priority: TeamPriority::High,
                at: "2026-11-17T10:00:00Z".parse().unwrap(),
            }),
            TeamHistoryEntry::Attempt(Box::new(TeamAttempt {
                worker: TeamWorker {
                    helper: Some(LEADER.parse().unwrap()),
                    agent: None,
                    name: "Demo1".into(),
                },
                cause: TeamAttemptCause::Fix,
                answers: Some(1),
                by: None,
                session: Some("5f0c7d2e".into()),
                branch: "cm/demo1/t2abc".into(),
                base: "abc123".into(),
                head: Some("def456".into()),
                started_at: "2026-11-17T10:01:00Z".parse().unwrap(),
                ended_at: "2026-11-17T10:09:00Z".parse().unwrap(),
                outcome: crate::TeamJobState::Review,
                note: None,
                note_kind: None,
                report: Some("Fixed both points".into()),
                changed_files: Some(3),
                diff_stat: None,
                commits: vec!["def456 Fix the review points".into()],
                worked_seconds: 480,
                tokens: Some(TeamTokens {
                    input: 1200,
                    output: 300,
                }),
            })),
            TeamHistoryEntry::Review(TeamReview {
                round: 2,
                by: TeamSpeaker::User,
                verdict: TeamVerdict::Accepted,
                text: String::new(),
                commit: Some("def456".into()),
                at: "2026-11-17T10:10:00Z".parse().unwrap(),
            }),
        ],
    };
    let value = serde_json::to_value(&history).unwrap();
    assert_eq!(value["entries"][0]["kind"], "created");
    assert_eq!(value["entries"][1]["kind"], "attempt");
    assert_eq!(value["entries"][1]["cause"], "fix");
    assert_eq!(value["entries"][1]["outcome"], "review");
    assert_eq!(value["entries"][2]["verdict"], "accepted");
    assert_eq!(
        serde_json::from_value::<TeamJobHistory>(value).unwrap(),
        history
    );
}

#[test]
fn settings_without_a_factory_switch_run() {
    let settings: TeamSettings = serde_json::from_value(json!({
        "instance": LEADER, "enabled": true, "helpers": []
    }))
    .unwrap();
    assert!(settings.factory_running);
    let factory: SetTeamFactory =
        serde_json::from_value(json!({"instance": "Demo", "running": false})).unwrap();
    assert!(!factory.running);
}

#[test]
fn acceptance_runs_round_trip() {
    let run = TeamAcceptance {
        leader: LEADER.parse().unwrap(),
        conversation: "5f0c7d2e-1111".into(),
        state: TeamAcceptanceState::Held,
        jobs: vec!["t1abc".into()],
        started_at: None,
        ended_at: None,
        reason: Some(TeamAcceptanceReason::LoopGuard),
        note: Some("20 background turns in the last hour".into()),
        worked_seconds: None,
        tokens: None,
    };
    let value = serde_json::to_value(&run).unwrap();
    assert_eq!(value["state"], "held");
    assert_eq!(value["reason"], "loop_guard");
    assert_eq!(
        serde_json::from_value::<TeamAcceptance>(value).unwrap(),
        run
    );
}
