//! Handoff packs on a team module with tasks put straight on its board: made from the board,
//! written by checkpoints and to-do lists, refreshed after runs, and read as text and with
//! their executors.
#![cfg(unix)]

use cm_proto::{
    Event, MAX_DECISIONS, MAX_PACK_REPORT_BYTES, TeamAttempt, TeamAttemptCause, TeamChangedFile,
    TeamDecision, TeamHandoffSource, TeamHandoverCause, TeamHistoryEntry, TeamJobItem,
    TeamJobPlace, TeamJobState, TeamMemberName, TeamMemberRef, TeamProgressCount, TeamProgressItem,
    TeamProgressState, TeamReassigned, TeamSpeaker, TeamTodo, TeamTodoStatus, TeamWorker,
    TeamWorkerKind,
};
use jiff::Timestamp;
use serde_json::json;
use tokio::sync::broadcast;

use super::super::checkpoint::Checkpoint;
use super::super::executors::{Current, add_steps, executors};
use super::super::render::{MAX_RENDERED_BYTES, render};
use super::*;
use crate::team::board::tests::entry;
use crate::team::git::Outcome;
use crate::team::testing::COMMIT;
use crate::team::tests::{Fixture, fixture};

pub(in crate::team) const TEAM: &str = "gabc12";

pub(in crate::team) fn place(role: Option<&str>) -> TeamJobPlace {
    TeamJobPlace {
        team: TEAM.into(),
        role: role.map(Into::into),
        goal: None,
        progress: None,
        handovers: 0,
        is_legacy: role.is_none(),
        work: None,
        placement: None,
        flow: cm_proto::TeamJobFlow::default(),
    }
}

pub(in crate::team) fn file(path: &str) -> TeamChangedFile {
    TeamChangedFile {
        path: path.into(),
        added: Some(3),
        removed: Some(1),
    }
}

/// A working task of the team's `coding` role on Lucky, on the board and stored.
/// The team the tests' tasks are in, with 監工 and 程式設計 and no members.
pub(in crate::team) fn role_team() -> cm_proto::Team {
    let role = |preset: cm_proto::TeamRolePreset| cm_proto::TeamRole {
        id: preset.id().into(),
        preset: Some(preset),
        name: None,
        duty: None,
        avatar: preset.default_avatar(),
        model: None,
        effort: None,
        rules: cm_proto::TeamRoleRules::default(),
        kinds: preset.default_kinds().to_vec(),
        has_own_kinds: false,
        members: Vec::new(),
    };
    cm_proto::Team {
        id: TEAM.into(),
        name: Some("Web".into()),
        from_account: None,
        folders: Vec::new(),
        rules: cm_proto::TeamRules::default(),
        factory_running: true,
        roles: vec![
            role(cm_proto::TeamRolePreset::Lead),
            role(cm_proto::TeamRolePreset::Coding),
        ],
        dispatch: cm_proto::TeamDispatchPolicy::default(),
        created_at: jiff::Timestamp::UNIX_EPOCH,
        updated_at: jiff::Timestamp::UNIX_EPOCH,
    }
}

pub(in crate::team) async fn role_task(fixture: &Fixture, id: &str) {
    fixture.team.put_role_team(role_team()).await;
    let mut task = entry(id, fixture.main, fixture.helper, TeamJobState::Working);
    task.job.place = Some(place(Some("coding")));
    task.job.title = "Fix login".into();
    task.job.helper_name = "Lucky".into();
    task.order.criteria = Some("The login test passes".into());
    task.base = COMMIT.into();
    fixture.team.board().insert(task);
    fixture.team.save(id).await;
}

pub(in crate::team) fn lucky(fixture: &Fixture) -> TeamMemberName {
    TeamMemberName {
        worker: TeamMemberRef::Account(fixture.helper),
        name: "Lucky".into(),
    }
}

fn checkpoint(value: serde_json::Value) -> Checkpoint {
    serde_json::from_value(value).unwrap()
}

fn item(text: &str, state: TeamProgressState) -> TeamProgressItem {
    TeamProgressItem {
        text: text.into(),
        state,
    }
}

fn packs_told(events: &mut broadcast::Receiver<Event>) -> Vec<u32> {
    let mut revisions = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let Event::TeamHandoff(pack) = event {
            revisions.push(pack.revision);
        }
    }
    revisions
}

fn progress_of(fixture: &Fixture, job: &str) -> Option<TeamProgressCount> {
    fixture.team.job(job)?.place?.progress
}

#[tokio::test]
async fn a_pack_starts_from_what_the_board_knows() {
    let fixture = fixture().await;
    role_task(&fixture, "t0001").await;
    if let Some(task) = fixture.team.board().get_mut("t0001") {
        task.outcome = Some(Outcome {
            files: vec![file("src/login.rs")],
            ..Outcome::default()
        });
        task.job.summary = Some("## Done\nFixed the reader".into());
    }
    let pack = fixture.team.handoff("t0001").await.unwrap();
    assert_eq!(pack.job, "t0001");
    assert_eq!(pack.goal, "Fix login");
    assert_eq!(pack.criteria.as_deref(), Some("The login test passes"));
    assert_eq!(pack.files, [file("src/login.rs")]);
    assert_eq!(pack.branch, "cm/h/t0001");
    assert_eq!(pack.base.as_deref(), Some(COMMIT));
    assert_eq!(
        pack.last_report.as_deref(),
        Some("## Done\nFixed the reader")
    );
    assert_eq!(pack.session.as_deref(), Some("s"));
    assert_eq!(pack.session_kind, Some(TeamWorkerKind::Account));
    assert_eq!(pack.source, TeamHandoffSource::Checkpoint);
    assert_eq!(pack.revision, 0);
    assert!(pack.progress.is_empty() && pack.updated_by.is_none());

    let mut old = entry("t0002", fixture.main, fixture.helper, TeamJobState::Working);
    fixture.team.board().insert(entry(
        "t0003",
        fixture.main,
        fixture.helper,
        TeamJobState::Working,
    ));
    old.job.place = Some(place(None));
    fixture.team.board().insert(old);
    assert!(fixture.team.handoff("t0003").await.is_none(), "no team");
    fixture
        .team
        .handoff_derived("t0003", &[("Read".into(), TeamProgressState::Done)])
        .await;
    fixture
        .team
        .handoff_after_run("t0003", Some("## Done"))
        .await;
    assert!(fixture.team.stored_handoff("t0003").await.is_none());
    assert!(
        fixture.team.handoff("t0002").await.is_some(),
        "an old task of a team"
    );
    assert!(fixture.team.handoff("t9999").await.is_none());
}

#[tokio::test]
async fn checkpoints_replace_the_checklist_and_add_decisions() {
    let fixture = fixture().await;
    role_task(&fixture, "t0001").await;
    let mut events = fixture.events.subscribe();
    let (pack, removed) = fixture
        .team
        .apply_checkpoint(
            "t0001",
            &checkpoint(json!({
                "summary": "Read the code",
                "progress": [
                    {"text": "Read the reader", "state": "done"},
                    {"text": "Fix the parser", "state": "doing"},
                    {"text": "Run the tests", "state": "todo"},
                ],
                "decisions": [{"text": "Keep the old format", "why": "Users have files in it"}],
                "open_questions": ["Is v1 still read?"],
            })),
            lucky(&fixture),
        )
        .await
        .unwrap();
    assert_eq!(removed, 0);
    assert_eq!(pack.revision, 1);
    assert_eq!(pack.progress.len(), 3);
    assert_eq!(pack.updated_by, Some(lucky(&fixture)));
    assert!(pack.updated_at.is_some());
    assert_eq!(
        progress_of(&fixture, "t0001"),
        Some(TeamProgressCount { done: 1, total: 3 })
    );
    assert_eq!(packs_told(&mut events), [1]);

    let (pack, _) = fixture
        .team
        .apply_checkpoint(
            "t0001",
            &checkpoint(json!({
                "summary": "Fixed the parser",
                "progress": [
                    {"text": "Read the reader", "state": "done"},
                    {"text": "Fix the parser", "state": "done"},
                    {"text": "Run the tests", "state": "doing"},
                ],
                "decisions": [{"text": "Parse lazily"}],
            })),
            lucky(&fixture),
        )
        .await
        .unwrap();
    assert_eq!(pack.revision, 2);
    assert_eq!(
        pack.decisions,
        [
            TeamDecision {
                text: "Keep the old format".into(),
                why: Some("Users have files in it".into())
            },
            TeamDecision {
                text: "Parse lazily".into(),
                why: None
            },
        ]
    );
    assert_eq!(
        pack.open_questions,
        ["Is v1 still read?"],
        "kept when not given"
    );
    assert_eq!(
        progress_of(&fixture, "t0001"),
        Some(TeamProgressCount { done: 2, total: 3 })
    );
    assert_eq!(fixture.team.handoff("t0001").await.unwrap(), pack, "kept");

    let (same, _) = fixture
        .team
        .apply_checkpoint(
            "t0001",
            &checkpoint(json!({"summary": "Still on it"})),
            lucky(&fixture),
        )
        .await
        .unwrap();
    assert_eq!(same.revision, 2, "nothing changed");
    assert_eq!(packs_told(&mut events), [2]);

    let decisions: Vec<serde_json::Value> = (0..MAX_DECISIONS)
        .map(|n| json!({"text": format!("Decision {n}")}))
        .collect();
    let (pack, _) = fixture
        .team
        .apply_checkpoint(
            "t0001",
            &checkpoint(json!({"summary": "Many", "decisions": decisions})),
            lucky(&fixture),
        )
        .await
        .unwrap();
    assert_eq!(pack.decisions.len(), MAX_DECISIONS);
    assert_eq!(pack.decisions[0].text, "Decision 0", "the oldest went");
    assert_eq!(
        pack.decisions[MAX_DECISIONS - 1].text,
        format!("Decision {}", MAX_DECISIONS - 1)
    );
}

#[tokio::test]
async fn checkpoints_are_checked_and_leave_secrets_out() {
    let fixture = fixture().await;
    role_task(&fixture, "t0001").await;
    let (pack, removed) = fixture
        .team
        .apply_checkpoint(
            "t0001",
            &checkpoint(json!({
                "summary": "Set up the client",
                "progress": [
                    {"text": "Configure the client\nGITHUB_TOKEN=ghp_abcdefghijklmnopqrstuvwxyz0123456789", "state": "done"},
                    {"text": "sk-proj-abcdefghijklmnop1234567890", "state": "todo"},
                ],
                "decisions": [{"text": "Use the API", "why": "password=hunter2"}],
                "open_questions": ["Which key? AKIAIOSFODNN7EXAMPLE"],
            })),
            lucky(&fixture),
        )
        .await
        .unwrap();
    assert_eq!(removed, 4);
    assert_eq!(
        pack.progress,
        [item("Configure the client", TeamProgressState::Done)]
    );
    assert_eq!(pack.decisions[0].why, None);
    assert!(pack.open_questions.is_empty());
    let text = serde_json::to_string(&pack).unwrap();
    assert!(!text.contains("ghp_") && !text.contains("sk-proj") && !text.contains("hunter2"));

    for (bad, says) in [
        (
            json!({"summary": "x", "progress": [{"text": "a".repeat(501), "state": "done"}]}),
            "at most 500",
        ),
        (
            json!({"summary": "x", "progress": [{"text": " ", "state": "done"}]}),
            "empty",
        ),
        (
            json!({"summary": "x", "open_questions": vec!["q"; 33]}),
            "at most 32",
        ),
        (
            json!({"summary": "x", "progress": vec![json!({"text": "a", "state": "todo"}); 65]}),
            "at most 64",
        ),
    ] {
        let refused = fixture
            .team
            .apply_checkpoint("t0001", &checkpoint(bad), lucky(&fixture))
            .await
            .unwrap_err();
        assert!(refused.contains(says), "{refused}");
    }
    assert!(serde_json::from_value::<Checkpoint>(json!({"summary": "x", "extra": 1})).is_err());
    assert!(
        serde_json::from_value::<Checkpoint>(
            json!({"summary": "x", "progress": [{"text": "a", "state": "maybe"}]})
        )
        .is_err()
    );
}

#[tokio::test]
async fn after_a_run_the_pack_follows_the_branch_and_keeps_the_report_short() {
    let fixture = fixture().await;
    role_task(&fixture, "t0001").await;
    let mut events = fixture.events.subscribe();
    fixture.team.handoff_after_run("t0001", None).await;
    assert!(packs_told(&mut events).is_empty(), "nothing new to keep");

    if let Some(task) = fixture.team.board().get_mut("t0001") {
        task.outcome = Some(Outcome {
            files: vec![file("src/a.rs"), file("README.md")],
            ..Outcome::default()
        });
        task.session = Some("next-session".into());
    }
    let report = format!(
        "## What I did\nFixed it\nAPI_KEY=sk-abcdefghijklmnopqrstuvwx12\n{}\nThe end",
        "middle line\n".repeat(2_000)
    );
    fixture.team.handoff_after_run("t0001", Some(&report)).await;
    let pack = fixture.team.handoff("t0001").await.unwrap();
    assert_eq!(pack.revision, 1);
    assert_eq!(pack.files.len(), 2);
    assert_eq!(pack.session.as_deref(), Some("next-session"));
    let kept = pack.last_report.unwrap();
    assert!(kept.len() <= MAX_PACK_REPORT_BYTES);
    assert!(kept.starts_with("## What I did\nFixed it\nmiddle line"));
    assert!(kept.ends_with("The end"));
    assert!(!kept.contains("sk-"));
    assert_eq!(packs_told(&mut events), [1]);

    fixture
        .team
        .handoff_after_run("t0001", Some("You've hit your limit · resets 5pm"))
        .await;
    let pack = fixture.team.handoff("t0001").await.unwrap();
    assert_eq!(pack.revision, 1, "a limit message is not a report");
}

#[tokio::test]
async fn to_do_lists_stand_in_until_the_member_checks_in() {
    let fixture = fixture().await;
    role_task(&fixture, "t0001").await;
    let todos = [
        ("Read".to_owned(), TeamProgressState::Done),
        (
            "Fix ghp_abcdefghijklmnopqrstuvwxyz0123456789".to_owned(),
            TeamProgressState::Doing,
        ),
        ("Test".to_owned(), TeamProgressState::Todo),
    ];
    fixture.team.handoff_derived("t0001", &todos).await;
    let pack = fixture.team.handoff("t0001").await.unwrap();
    assert_eq!(pack.source, TeamHandoffSource::Derived);
    assert_eq!(
        pack.progress,
        [
            item("Read", TeamProgressState::Done),
            item("Test", TeamProgressState::Todo)
        ]
    );
    assert_eq!(pack.updated_by, Some(lucky(&fixture)));
    assert_eq!(
        progress_of(&fixture, "t0001"),
        Some(TeamProgressCount { done: 1, total: 2 })
    );
    fixture.team.handoff_derived("t0001", &todos).await;
    assert_eq!(
        fixture.team.handoff("t0001").await.unwrap().revision,
        1,
        "the same list"
    );

    fixture
        .team
        .apply_checkpoint(
            "t0001",
            &checkpoint(json!({"summary": "x", "progress": [{"text": "Mine", "state": "doing"}]})),
            lucky(&fixture),
        )
        .await
        .unwrap();
    fixture.team.handoff_derived("t0001", &todos[..1]).await;
    let pack = fixture.team.handoff("t0001").await.unwrap();
    assert_eq!(pack.source, TeamHandoffSource::Checkpoint);
    assert_eq!(pack.progress, [item("Mine", TeamProgressState::Doing)]);
}

#[test]
fn to_do_lists_are_read_from_the_transcript() {
    let items = [
        TeamJobItem::Todos { items: Vec::new() },
        TeamJobItem::Todos {
            items: [
                ("Read", TeamTodoStatus::Completed),
                ("Fix", TeamTodoStatus::InProgress),
                ("Test", TeamTodoStatus::Pending),
            ]
            .into_iter()
            .map(|(content, status)| TeamTodo {
                content: content.into(),
                status,
                active_form: None,
            })
            .collect(),
        },
    ];
    let expected = vec![
        ("Read".to_owned(), TeamProgressState::Done),
        ("Fix".to_owned(), TeamProgressState::Doing),
        ("Test".to_owned(), TeamProgressState::Todo),
    ];
    assert_eq!(todos_of_item(&items[1]), Some(expected));
    assert_eq!(todos_of_item(&items[0]), Some(Vec::new()));
}

#[tokio::test]
async fn a_pack_too_large_to_keep_drops_its_oldest_decisions_first() {
    let fixture = fixture().await;
    role_task(&fixture, "t0001").await;
    // Two bytes a character: 64 decisions are far more than a pack holds.
    let long = |n: usize| format!("{n} {}", "é".repeat(490));
    for round in 0..3 {
        let decisions: Vec<serde_json::Value> = (0..40)
            .map(|n| json!({"text": long(round * 100 + n), "why": long(n)}))
            .collect();
        fixture
            .team
            .apply_checkpoint(
                "t0001",
                &checkpoint(json!({"summary": "x", "decisions": decisions})),
                lucky(&fixture),
            )
            .await
            .unwrap();
    }
    let pack = fixture.team.handoff("t0001").await.unwrap();
    assert!(serde_json::to_vec(&pack).unwrap().len() <= MAX_PACK_BYTES);
    assert!(pack.decisions.len() < MAX_DECISIONS);
    assert!(
        pack.decisions.last().unwrap().text.starts_with("239 "),
        "the newest kept"
    );
}

#[test]
fn a_pack_reads_from_what_is_left() {
    let pack = TeamHandoff {
        job: "t0001".into(),
        goal: "Fix login".into(),
        criteria: None,
        progress: vec![
            item("Read the reader", TeamProgressState::Done),
            item("Run the tests", TeamProgressState::Todo),
            item("Fix the parser", TeamProgressState::Doing),
        ],
        decisions: vec![TeamDecision {
            text: "Keep the old format".into(),
            why: Some("Users have files in it".into()),
        }],
        open_questions: vec!["Is v1 still read?".into()],
        files: vec![file("src/login.rs")],
        branch: "cm/h/t0001".into(),
        base: Some(COMMIT.into()),
        last_report: Some("## Done\nMost of it".into()),
        session: None,
        session_kind: None,
        source: TeamHandoffSource::Checkpoint,
        revision: 3,
        updated_at: None,
        updated_by: None,
    };
    let text = render(&pack);
    let at = |needle: &str| {
        text.find(needle)
            .unwrap_or_else(|| panic!("{needle} in {text}"))
    };
    assert!(text.starts_with("# Handoff pack: Fix login"));
    assert!(at("[in progress] Fix the parser") < at("[to do] Run the tests"));
    assert!(at("[to do] Run the tests") < at("## Done"));
    assert!(at("## Done") < at("- Read the reader"));
    assert!(at("- Read the reader") < at("Keep the old format"));
    assert!(at("Why: Users have files in it") < at("Is v1 still read?"));
    assert!(at("Is v1 still read?") < at("Branch `cm/h/t0001`, started from `0123456789ab`"));
    assert!(at("- src/login.rs (+3 −1)") < at("## Start of the last report"));
    assert!(text.ends_with("Most of it"));

    let huge = TeamHandoff {
        progress: (0..64)
            .map(|n| item(&format!("{n} {}", "x".repeat(490)), TeamProgressState::Todo))
            .collect(),
        ..pack
    };
    let text = render(&huge);
    assert!(text.len() <= MAX_RENDERED_BYTES);
    assert!(text.contains("[to do] 0 "));
    assert!(text.ends_with("[… the rest of the pack is left out …]"));
}

fn worker(fixture: &Fixture, account: bool) -> TeamWorker {
    if account {
        TeamWorker {
            helper: Some(fixture.helper),
            agent: None,
            name: "Lucky".into(),
        }
    } else {
        TeamWorker {
            helper: None,
            agent: Some("a1".into()),
            name: "Codex".into(),
        }
    }
}

fn attempt(worker: TeamWorker, from: i64, to: i64) -> TeamHistoryEntry {
    TeamHistoryEntry::Attempt(Box::new(TeamAttempt {
        worker,
        cause: TeamAttemptCause::Task,
        answers: None,
        by: None,
        session: None,
        branch: "cm/h/t0001".into(),
        base: COMMIT.into(),
        head: None,
        started_at: Timestamp::from_second(from).unwrap(),
        ended_at: Timestamp::from_second(to).unwrap(),
        outcome: TeamJobState::Paused,
        note: None,
        note_kind: None,
        report: None,
        changed_files: None,
        diff_stat: None,
        commits: Vec::new(),
        worked_seconds: 1,
        tokens: None,
    }))
}

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(second).unwrap()
}

#[tokio::test]
async fn executors_come_from_runs_and_reassignments() {
    let fixture = fixture().await;
    let codex = TeamMemberName {
        worker: TeamMemberRef::Agent("a1".into()),
        name: "Codex".into(),
    };
    let history = [
        attempt(worker(&fixture, true), 100, 200),
        attempt(worker(&fixture, true), 210, 300),
        TeamHistoryEntry::Reassigned(TeamReassigned {
            by: TeamSpeaker::Leader,
            from: worker(&fixture, true),
            context_lost: true,
            cause: Some(TeamHandoverCause::WeeklyLimit),
            to: None,
            at: at(310),
        }),
        attempt(worker(&fixture, false), 314, 400),
    ];
    let stretches = executors(&history, None, false);
    assert_eq!(stretches.len(), 2);
    assert_eq!(stretches[0].worker, lucky(&fixture));
    assert_eq!(
        (stretches[0].from, stretches[0].to),
        (at(100), Some(at(310)))
    );
    assert_eq!(
        stretches[0].left_because,
        Some(TeamHandoverCause::WeeklyLimit)
    );
    assert!(!stretches[0].context_kept);
    assert_eq!(stretches[0].handover_ms, Some(4_000));
    assert_eq!(stretches[1].worker, codex);
    assert_eq!(
        (stretches[1].from, stretches[1].to),
        (at(314), None),
        "still its member"
    );
    assert_eq!(
        executors(&history, None, true)[1].to,
        Some(at(400)),
        "finished"
    );

    let running = executors(
        &history,
        Some(Current {
            worker: codex.clone(),
            started_at: at(500),
        }),
        false,
    );
    assert_eq!(running.len(), 2);
    assert_eq!((running[1].from, running[1].to), (at(314), None));

    let mut stretches = executors(&history, None, false);
    let progress = [
        item("Read", TeamProgressState::Done),
        item("Fix", TeamProgressState::Done),
        item("Test", TeamProgressState::Doing),
        item("Ship", TeamProgressState::Done),
    ];
    let marks = [
        ("Read".to_owned(), (lucky(&fixture).worker, at(150))),
        ("Fix".to_owned(), (codex.worker.clone(), at(350))),
        ("Test".to_owned(), (codex.worker.clone(), at(360))),
    ]
    .into_iter()
    .collect();
    add_steps(&mut stretches, &progress, &marks);
    assert_eq!(stretches[0].steps, [1]);
    assert_eq!(stretches[1].steps, [2], "done now, and by whom is known");
}

#[tokio::test]
async fn the_handoff_view_names_who_finished_what() {
    let fixture = fixture().await;
    role_task(&fixture, "t0001").await;
    fixture
        .team
        .add_history("t0001", attempt(worker(&fixture, true), 100, 200))
        .await;
    if let Some(task) = fixture.team.board().get_mut("t0001") {
        task.job.run_started_at = Some(at(210));
    }
    fixture
        .team
        .apply_checkpoint(
            "t0001",
            &checkpoint(json!({"summary": "x", "progress": [
                {"text": "Read", "state": "done"},
                {"text": "Fix", "state": "doing"},
            ]})),
            lucky(&fixture),
        )
        .await
        .unwrap();
    let view = fixture.team.handoff_view("t0001", None).await.unwrap();
    assert_eq!(view.handoff.revision, 1);
    assert_eq!(view.executors.len(), 1);
    assert_eq!(view.executors[0].from, at(100));
    assert_eq!(view.executors[0].to, None);
    assert_eq!(view.executors[0].steps, [1]);
    assert_eq!(view.next, None);
}
