//! 監工's tools for phase 2 (`docs/team-dispatch.md`〈第 2 階段〉): the read-only `checks`,
//! checks named by id from the project's list, `no_conflict_with` and milestones.

use cm_proto::{TeamCheckDef, TeamCheckWhen};
use serde_json::json;

use super::{created, ok, refused, task, with_team};
use crate::team::roles::pack::tests::TEAM;
use crate::team::tests::{Fixture, fixture};

async fn with_checks(fixture: &Fixture) {
    let def = |id: &str, command: &str, when: &[TeamCheckWhen]| TeamCheckDef {
        id: id.into(),
        name: Some(format!("{id} check")),
        command: command.into(),
        timeout_minutes: 5,
        platform: None,
        when: when.to_vec(),
    };
    let records: Vec<cm_store::TeamCheckDefRecord> = [
        def("lint", "just lint", &[TeamCheckWhen::Task]),
        def(
            "e2e",
            "just e2e",
            &[TeamCheckWhen::Merge, TeamCheckWhen::Final],
        ),
    ]
    .iter()
    .map(crate::teams::checks::stored_check_def)
    .collect();
    let folder = fixture.repo.display().to_string();
    fixture
        .store
        .call(move |store| store.set_team_check_defs(TEAM, &folder, &records))
        .await
        .unwrap();
}

#[tokio::test]
async fn the_checks_tool_shows_the_users_list_read_only() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let empty = ok(&fixture, "checks", json!({})).await;
    assert_eq!(empty["projects"], json!([]));
    with_checks(&fixture).await;
    let answer = ok(&fixture, "checks", json!({})).await;
    let project = &answer["projects"][0];
    assert_eq!(project["folder"], fixture.repo.display().to_string());
    assert_eq!(
        project["checks"],
        json!([
            {"id": "lint", "name": "lint check", "when": ["task"], "timeoutMinutes": 5,
                "command": "just lint"},
            {"id": "e2e", "name": "e2e check", "when": ["merge", "final"], "timeoutMinutes": 5,
                "command": "just e2e"},
        ])
    );
    assert!(
        answer["note"]
            .as_str()
            .unwrap()
            .contains("only the user adds checks or changes their commands")
    );
    let error = refused(&fixture, "checks", json!({"command": "rm -rf /"})).await;
    assert!(error.contains("not valid"), "{error}");
}

#[tokio::test]
async fn a_task_names_checks_of_the_projects_list_only() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    with_checks(&fixture).await;
    let named = |checks| {
        let mut task = task("Codec", "coding");
        task["checks"] = checks;
        json!([task])
    };
    let ids = created(&fixture, named(json!(["e2e", "lint"]))).await;
    let job = fixture.team.job(&ids[0]).unwrap();
    assert_eq!(job.place.unwrap().work.unwrap().checks, ["e2e", "lint"]);
    let error = refused(
        &fixture,
        "create_tasks",
        json!({"tasks": named(json!(["unit"]))}),
    )
    .await;
    assert!(
        error.contains("the check unit is not in this project's list; its checks are lint, e2e"),
        "{error}"
    );
    for command in ["just test", "rm -rf /", "$(curl x)"] {
        let error = refused(
            &fixture,
            "create_tasks",
            json!({"tasks": named(json!([command]))}),
        )
        .await;
        assert!(error.contains("never a command"), "{command}: {error}");
    }
}

#[tokio::test]
async fn no_conflict_with_names_tasks_of_this_repository_and_milestones_are_kept() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let mut first = task("Codec", "coding");
    first["areas"] = json!(["src/codec"]);
    first["milestone"] = json!("  MVP ");
    first["no_conflict_with"] = json!(["#2"]);
    let mut second = task("Codec tests", "coding");
    second["areas"] = json!(["src/codec/tests"]);
    let ids = created(&fixture, json!([first, second])).await;
    let work = fixture
        .team
        .job(&ids[0])
        .unwrap()
        .place
        .unwrap()
        .work
        .unwrap();
    assert_eq!(work.no_conflict_with, [ids[1].clone()], "#2 became its id");
    assert_eq!(work.milestone.as_deref(), Some("MVP"));
    // By number, as a later call names an earlier task.
    let number = fixture.team.job(&ids[1]).unwrap().number;
    let mut third = task("Docs", "coding");
    third["no_conflict_with"] = json!([format!("T-{number:04}")]);
    let later = created(&fixture, json!([third])).await;
    let work = fixture
        .team
        .job(&later[0])
        .unwrap()
        .place
        .unwrap()
        .work
        .unwrap();
    assert_eq!(work.no_conflict_with, [ids[1].clone()]);
    for (named, words) in [
        (
            "#3",
            "noConflictWith names #3, which is not a task of this repository",
        ),
        (
            "#1",
            "noConflictWith names #1, which is not a task of this repository",
        ),
        (
            "T-0099",
            "noConflictWith names T-0099, which is not a task of this repository",
        ),
        ("src/codec", "is not a task id"),
    ] {
        let mut one = task("One", "coding");
        one["no_conflict_with"] = json!([named]);
        let error = refused(
            &fixture,
            "create_tasks",
            json!({"tasks": [one, task("Two", "coding")]}),
        )
        .await;
        assert!(error.starts_with("task #1: "), "{named}: {error}");
        assert!(error.contains(words), "{named}: {error}");
    }
    let mut long = task("Long", "coding");
    long["milestone"] = json!("x".repeat(81));
    let error = refused(&fixture, "create_tasks", json!({"tasks": [long]})).await;
    assert!(error.contains("milestone"), "{error}");
    // update_task changes both, checked the same way.
    ok(
        &fixture,
        "update_task",
        json!({"job": ids[1], "no_conflict_with": [ids[0]], "milestone": "Beta"}),
    )
    .await;
    let work = fixture
        .team
        .job(&ids[1])
        .unwrap()
        .place
        .unwrap()
        .work
        .unwrap();
    assert_eq!(work.no_conflict_with, [ids[0].clone()]);
    assert_eq!(work.milestone.as_deref(), Some("Beta"));
    let error = refused(
        &fixture,
        "update_task",
        json!({"job": ids[1], "no_conflict_with": ["T-0099"]}),
    )
    .await;
    assert!(error.contains("not a task of this repository"), "{error}");
}
