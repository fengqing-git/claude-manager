//! 監工's tools for phase 3 (`docs/team-dispatch.md`〈第 3 階段〉, part B3): `set_matrix` and its
//! limits, the matrix and platforms in `checks`, the reminder when a platform is checked
//! nowhere, the goal's task limit before anything is created, and each member's record in
//! `roles`.

use cm_proto::{TeamCheckDef, TeamCheckWhen, TeamMemberRef, TeamSpeaker, WorkPlatform};
use cm_store::{TeamGoalRecord, TeamIntegrationRecord, TeamMatrixResultRecord};
use jiff::Timestamp;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::{GOAL, created, lead_call, ok, refused, task, with_team};
use crate::team::roles::pack::tests::TEAM;
use crate::team::tests::{Fixture, fixture};

/// The goal 監工 leads, over the fixture's repository, with the project's checks: `unit`
/// anywhere (marked task), `e2e` on Mac only, `lint` at the end.
async fn with_goal(fixture: &Fixture) {
    with_team(fixture).await;
    let folder = fixture.repo.display().to_string();
    let def = |id: &str, platform, when: &[TeamCheckWhen]| TeamCheckDef {
        id: id.into(),
        name: None,
        command: format!("just {id}"),
        timeout_minutes: 5,
        platform,
        when: when.to_vec(),
    };
    let records: Vec<cm_store::TeamCheckDefRecord> = [
        def("unit", None, &[TeamCheckWhen::Task]),
        def("e2e", Some(WorkPlatform::Mac), &[TeamCheckWhen::Merge]),
        def("lint", None, &[TeamCheckWhen::Final]),
    ]
    .iter()
    .map(crate::teams::checks::stored_check_def)
    .collect();
    fixture
        .store
        .call(move |store| {
            store.save_team_goal(&TeamGoalRecord {
                id: GOAL.into(),
                team: TEAM.into(),
                title: "Ship the editor".into(),
                folder: folder.clone(),
                session: None,
                lead: None,
                state: "running".into(),
                is_archived: false,
                lead_changes: "[]".into(),
                created_at: Timestamp::UNIX_EPOCH,
                updated_at: Timestamp::UNIX_EPOCH,
            })?;
            store.set_team_check_defs(TEAM, &folder, &records)
        })
        .await
        .unwrap();
}

/// `set_matrix`'s refusal: what it says, why, and which cell.
async fn matrix_refused(fixture: &Fixture, cells: Value) -> Value {
    let (answer, is_error) = lead_call(fixture, "set_matrix", json!({"cells": cells})).await;
    assert!(is_error, "{answer}");
    answer
}

/// Every account member builds in its own Linux: nobody builds on this computer.
async fn all_in_linux(fixture: &Fixture) {
    for account in [fixture.helper, fixture.other] {
        fixture
            .store
            .call(move |store| {
                let mut instance = store.instance(account)?.unwrap();
                instance.build_place = cm_model::BuildPlace::Linux;
                store.update_instance(&instance)
            })
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn set_matrix_names_checks_of_the_list_on_platforms_the_team_serves() {
    let fixture = fixture().await;
    with_goal(&fixture).await;
    let set = ok(
        &fixture,
        "set_matrix",
        json!({"cells": [{"platform": "linux", "check": "unit"}]}),
    )
    .await;
    assert_eq!(
        set["cells"],
        json!([{"platform": "linux", "check": "unit"}])
    );
    assert!(
        set["note"]
            .as_str()
            .unwrap()
            .contains("the project's own final checks"),
        "{set}"
    );
    let kept = fixture
        .store
        .call(|store| store.team_goal_matrix(GOAL))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(kept.set_by.as_deref(), Some("leader"));
    let again = ok(
        &fixture,
        "set_matrix",
        json!({"cells": [{"platform": "linux", "check": "unit"}]}),
    )
    .await;
    assert!(again["note"].as_str().unwrap().contains("nothing changed"));

    let unknown = matrix_refused(
        &fixture,
        json!([{"platform": "linux", "check": "unit"}, {"platform": "linux", "check": "fuzz"}]),
    )
    .await;
    assert_eq!(unknown["reason"], "unknown_check");
    assert_eq!(unknown["index"], 1);
    assert!(
        unknown["error"]
            .as_str()
            .unwrap()
            .contains("only the user adds checks")
    );
    let command = matrix_refused(
        &fixture,
        json!([{"platform": "linux", "check": "rm -rf /"}]),
    )
    .await;
    assert_eq!(command["reason"], "bad_id");
    let elsewhere = if cfg!(windows) { "mac" } else { "windows" };
    let unavailable =
        matrix_refused(&fixture, json!([{"platform": elsewhere, "check": "unit"}])).await;
    assert_eq!(unavailable["reason"], "platform_unavailable");
    let mismatch = matrix_refused(&fixture, json!([{"platform": "linux", "check": "e2e"}])).await;
    assert_eq!(mismatch["reason"], "platform_mismatch");
    // Only its own goal: there is no goal to name.
    let (answer, is_error) = lead_call(
        &fixture,
        "set_matrix",
        json!({"goal": "ozzzzz", "cells": []}),
    )
    .await;
    assert!(
        is_error && answer["error"].as_str().unwrap().contains("goal"),
        "{answer}"
    );

    if cfg!(target_os = "macos") {
        let mac = ok(
            &fixture,
            "set_matrix",
            json!({"cells": [{"platform": "mac", "check": "e2e"}]}),
        )
        .await;
        assert_eq!(
            mac["cells"][0]["platform"], "mac",
            "members build on this Mac"
        );
        all_in_linux(&fixture).await;
        let nobody = matrix_refused(&fixture, json!([{"platform": "mac", "check": "unit"}])).await;
        assert_eq!(nobody["reason"], "no_member_for_platform");
        assert_eq!(nobody["index"], 0);
    }
}

#[tokio::test]
async fn set_matrix_allows_ten_calls_an_hour_for_a_goal() {
    let fixture = fixture().await;
    with_goal(&fixture).await;
    // Refused calls do not count.
    for _ in 0..crate::team::matrix::MAX_LEAD_SETS_PER_HOUR + 2 {
        let refused =
            matrix_refused(&fixture, json!([{"platform": "linux", "check": "fuzz"}])).await;
        assert_eq!(refused["reason"], "unknown_check");
    }
    for _ in 0..crate::team::matrix::MAX_LEAD_SETS_PER_HOUR {
        ok(
            &fixture,
            "set_matrix",
            json!({"cells": [{"platform": "linux", "check": "unit"}]}),
        )
        .await;
    }
    let limited = matrix_refused(&fixture, json!([])).await;
    assert_eq!(limited["reason"], "rate_limited");
    assert!(
        fixture
            .store
            .call(|store| store.team_goal_matrix(GOAL))
            .await
            .unwrap()
            .is_some(),
        "the eleventh call changed nothing"
    );
}

/// The person sets the goal's matrix, as `teams.setGoalMatrix` does.
async fn owner_sets(fixture: &Fixture, cells: &[(WorkPlatform, &str)]) {
    let cells = cells
        .iter()
        .map(|(platform, check)| cm_proto::TeamMatrixCell {
            platform: *platform,
            check: (*check).into(),
        })
        .collect();
    fixture
        .team
        .set_goal_matrix(GOAL, cells, TeamSpeaker::User)
        .await
        .unwrap();
}

/// Each cell and who set it, as the store keeps them.
async fn setters(fixture: &Fixture) -> Vec<(String, String, String)> {
    fixture
        .store
        .call(|store| store.team_goal_matrix_setters(GOAL))
        .await
        .unwrap()
        .into_iter()
        .map(|(cell, set_by)| (cell.platform, cell.check, set_by))
        .collect()
}

fn kept(cells: &[(&str, &str, &str)]) -> Vec<(String, String, String)> {
    cells
        .iter()
        .map(|(platform, check, set_by)| ((*platform).into(), (*check).into(), (*set_by).into()))
        .collect()
}

/// 監工 adds to the cells the person set: theirs stay the person's, the new ones are its own.
#[tokio::test]
async fn the_lead_adds_to_the_users_matrix() {
    let fixture = fixture().await;
    with_goal(&fixture).await;
    owner_sets(&fixture, &[(WorkPlatform::Linux, "lint")]).await;
    let added = ok(
        &fixture,
        "set_matrix",
        json!({"cells": [
            {"platform": "linux", "check": "lint"},
            {"platform": "linux", "check": "unit"},
        ]}),
    )
    .await;
    assert_eq!(added["cells"].as_array().unwrap().len(), 2);
    assert_eq!(
        setters(&fixture).await,
        kept(&[("linux", "lint", "user"), ("linux", "unit", "leader")])
    );
    let shown = ok(&fixture, "checks", json!({})).await;
    assert_eq!(
        shown["matrix"]["cells"],
        json!([
            {"platform": "linux", "check": "lint", "setBy": "user"},
            {"platform": "linux", "check": "unit", "setBy": "leader"},
        ])
    );
    assert_eq!(shown["matrix"]["setBy"], "leader", "監工 set it last");
}

/// 監工 can neither clear the person's matrix nor leave one of their cells out.
#[tokio::test]
async fn the_lead_cannot_remove_a_users_cell() {
    let fixture = fixture().await;
    with_goal(&fixture).await;
    owner_sets(
        &fixture,
        &[(WorkPlatform::Linux, "lint"), (WorkPlatform::Linux, "unit")],
    )
    .await;
    let before = setters(&fixture).await;
    for cells in [
        json!([]),
        json!([{"platform": "linux", "check": "lint"}]),
        json!([{"platform": "linux", "check": "lint"}, {"platform": "mac", "check": "e2e"}]),
    ] {
        let refused = matrix_refused(&fixture, cells.clone()).await;
        assert_eq!(refused["reason"], "owner_cells", "{cells}");
        assert!(refused.get("index").is_none(), "{refused}");
        let said = refused["error"].as_str().unwrap();
        assert!(
            said.contains("the user set ")
                && said.contains("linux / unit")
                && said.contains("only the user removes"),
            "{said}"
        );
        assert_eq!(setters(&fixture).await, before, "the person's cells stay");
    }
    // The person may still change anything.
    owner_sets(&fixture, &[(WorkPlatform::Linux, "lint")]).await;
    assert_eq!(setters(&fixture).await, kept(&[("linux", "lint", "user")]));
}

/// 監工 replaces and removes the cells it set itself, the person's staying as they were.
#[tokio::test]
async fn the_lead_replaces_its_own_cells() {
    let fixture = fixture().await;
    with_goal(&fixture).await;
    ok(
        &fixture,
        "set_matrix",
        json!({"cells": [{"platform": "linux", "check": "unit"}]}),
    )
    .await;
    let replaced = ok(
        &fixture,
        "set_matrix",
        json!({"cells": [{"platform": "linux", "check": "lint"}]}),
    )
    .await;
    assert_eq!(
        replaced["cells"],
        json!([{"platform": "linux", "check": "lint"}])
    );
    assert_eq!(
        setters(&fixture).await,
        kept(&[("linux", "lint", "leader")])
    );
    // With a cell of the person's beside its own, it changes only its own.
    owner_sets(
        &fixture,
        &[(WorkPlatform::Linux, "unit"), (WorkPlatform::Linux, "lint")],
    )
    .await;
    ok(
        &fixture,
        "set_matrix",
        json!({"cells": [
            {"platform": "linux", "check": "unit"},
            {"platform": "linux", "check": "lint"},
            {"platform": "mac", "check": "unit"},
        ]}),
    )
    .await;
    ok(
        &fixture,
        "set_matrix",
        json!({"cells": [
            {"platform": "linux", "check": "unit"},
            {"platform": "linux", "check": "lint"},
        ]}),
    )
    .await;
    assert_eq!(
        setters(&fixture).await,
        kept(&[("linux", "unit", "user"), ("linux", "lint", "user")]),
        "its own Mac cell went; the person's stayed theirs"
    );
}

/// Removing is setting no cells, when 監工 set them all.
#[tokio::test]
async fn an_empty_matrix_removes_it() {
    let fixture = fixture().await;
    with_goal(&fixture).await;
    ok(
        &fixture,
        "set_matrix",
        json!({"cells": [{"platform": "linux", "check": "lint"}]}),
    )
    .await;
    let removed = ok(&fixture, "set_matrix", json!({"cells": []})).await;
    assert_eq!(removed["cells"], json!([]));
    assert!(
        removed["note"]
            .as_str()
            .unwrap()
            .contains("its final acceptance is the project's final checks")
    );
}

#[tokio::test]
async fn checks_shows_the_goals_matrix_and_where_a_matrix_may_check() {
    let fixture = fixture().await;
    with_goal(&fixture).await;
    let empty = ok(&fixture, "checks", json!({})).await;
    assert_eq!(empty["matrix"], json!({"cells": [], "results": []}));
    ok(
        &fixture,
        "set_matrix",
        json!({"cells": [{"platform": "linux", "check": "unit"}]}),
    )
    .await;
    let (head, old) = ("c".repeat(40), "b".repeat(40));
    let repository = fixture.repo.display().to_string();
    let result = |check: &str, outcome: &str, commit: &str| TeamMatrixResultRecord {
        platform: "linux".into(),
        check: check.into(),
        outcome: outcome.into(),
        exit_code: Some(0),
        output: "secret-looking output stays out".into(),
        commit: commit.into(),
        started_at: Timestamp::UNIX_EPOCH,
        ended_at: Timestamp::UNIX_EPOCH,
    };
    let results = [
        result("unit", "passed", &head),
        result("lint", "failed", &old),
    ];
    let integration = TeamIntegrationRecord {
        team: TEAM.into(),
        goal: GOAL.into(),
        repository,
        branch: "cm/goal/oabc12".into(),
        base: old.clone(),
        head: Some(head.clone()),
        work_branch: Some("main".into()),
        synced: None,
        worktree: None,
        state: "failed".into(),
        problem: None,
        note: None,
        last_check: None,
        final_rounds: 1,
        landed: None,
        created_at: Timestamp::UNIX_EPOCH,
        updated_at: Timestamp::UNIX_EPOCH,
    };
    fixture
        .store
        .call(move |store| {
            store.save_team_integration(&integration)?;
            store.save_team_matrix_results(GOAL, &results)
        })
        .await
        .unwrap();
    let answer = ok(&fixture, "checks", json!({})).await;
    assert_eq!(
        answer["matrix"],
        json!({
            "cells": [{"platform": "linux", "check": "unit", "setBy": "leader"}],
            "setBy": "leader",
            "results": [
                {"platform": "linux", "check": "unit", "outcome": "passed", "commit": head,
                    "isCurrent": true},
                {"platform": "linux", "check": "lint", "outcome": "failed", "commit": old,
                    "isCurrent": false},
            ],
        })
    );
    let expected = if cfg!(target_os = "macos") {
        json!(["linux", "mac"])
    } else {
        json!(["linux", "windows"])
    };
    assert_eq!(
        answer["platforms"], expected,
        "accounts build on this computer"
    );
    assert!(
        answer["note"]
            .as_str()
            .unwrap()
            .contains("per platform in set_matrix")
    );
    all_in_linux(&fixture).await;
    let answer = ok(&fixture, "checks", json!({})).await;
    assert_eq!(answer["platforms"], json!(["linux"]));
}

#[tokio::test]
async fn create_tasks_says_once_when_a_platform_is_checked_nowhere_at_the_end() {
    let fixture = fixture().await;
    with_goal(&fixture).await;
    let with_platform = |title: &str, platform: &str| {
        let mut task = task(title, "coding");
        task["platform"] = json!(platform);
        json!([task])
    };
    let note = |answer: &Value| answer["note"].as_str().unwrap_or_default().to_owned();
    let first = ok(
        &fixture,
        "create_tasks",
        json!({"tasks": with_platform("Codec", "linux_and_mac")}),
    )
    .await;
    let said = note(&first);
    assert!(
        said.contains(
            "This goal's acceptance matrix has no mac cell: use set_matrix so the end result is \
             checked there too."
        ),
        "{said}"
    );
    assert!(
        !said.contains("no linux cell"),
        "lint checks Linux at the end: {said}"
    );
    assert!(said.contains("factory is paused"), "both notes: {said}");
    let again = ok(
        &fixture,
        "create_tasks",
        json!({"tasks": with_platform("Player", "mac")}),
    )
    .await;
    assert!(!note(&again).contains("acceptance matrix"), "told once");
    let windows = ok(
        &fixture,
        "create_tasks",
        json!({"tasks": with_platform("Installer", "any")}),
    )
    .await;
    assert!(!note(&windows).contains("acceptance matrix"));
}

#[tokio::test]
async fn the_goals_task_limit_refuses_the_whole_batch_before_anything_is_made() {
    let fixture = fixture().await;
    with_goal(&fixture).await;
    let limit = "The user allows at most 3 tasks in this goal and it has 2; these 2 would make 4.";
    fixture
        .team
        .integration
        .matrices
        .say_budget(Some(limit.to_owned()));
    let error = refused(
        &fixture,
        "create_tasks",
        json!({"tasks": [task("Codec", "coding"), task("Tests", "testing")]}),
    )
    .await;
    assert_eq!(error, limit);
    assert_eq!(
        fixture.team.board().entries().count(),
        0,
        "nothing was made"
    );
    let error = refused(
        &fixture,
        "delegate",
        json!({"role": "coding", "account": "Lucky", "task": "Do it", "title": "Codec"}),
    )
    .await;
    assert_eq!(error, limit);
    assert_eq!(fixture.team.integration.matrices.budget_asked(), [2, 1]);

    fixture.team.integration.matrices.say_budget(None);
    let ids = created(&fixture, json!([task("Codec", "coding")])).await;
    assert_eq!(ids.len(), 1);
    assert_eq!(fixture.team.integration.matrices.budget_asked(), [1]);
    // The person's own tasks are never held to it.
    fixture
        .team
        .integration
        .matrices
        .say_budget(Some(limit.to_owned()));
    let dispatch = crate::team::roles::create::Dispatch {
        team: TEAM.into(),
        goal: Some(GOAL.into()),
        conversation: None,
        lead: None,
        by: TeamSpeaker::User,
        spawned: None,
    };
    let made = fixture
        .team
        .create_role_tasks(
            dispatch,
            &fixture.repo.display().to_string(),
            vec![cm_proto::TeamNewTask {
                title: "By hand".into(),
                task: "Do it".into(),
                role: Some("coding".into()),
                criteria: None,
                priority: None,
                risk: None,
                eligibility: None,
                depends_on: Vec::new(),
                base: None,
                model: None,
                effort: None,
                timeout_minutes: None,
                work: None,
            }],
        )
        .await
        .unwrap();
    assert_eq!(made.len(), 1);
    assert!(fixture.team.integration.matrices.budget_asked().is_empty());
}

/// With part A3's limit itself: the goal's tasks so far count, the tasks 監工 does itself do
/// not, and a batch over the limit makes nothing.
#[tokio::test]
async fn the_users_task_limit_holds_the_leads_dispatch() {
    let fixture = fixture().await;
    with_goal(&fixture).await;
    let mut team = fixture.team.role_team(TEAM).await.unwrap();
    team.dispatch.goal_max_tasks = Some(2);
    fixture.team.put_role_team(team).await;
    let ids = created(&fixture, json!([task("Codec", "coding")])).await;
    assert_eq!(ids.len(), 1);
    let error = refused(
        &fixture,
        "create_tasks",
        json!({"tasks": [task("Player", "coding"), task("Tests", "testing")]}),
    )
    .await;
    assert!(
        error.starts_with(
            "The user allows at most 2 tasks in this goal and it has 1; these 2 would make 3. \
             You can hand out 1 more."
        ),
        "{error}"
    );
    assert_eq!(
        fixture.team.board().entries().count(),
        1,
        "nothing more was made"
    );
    assert_eq!(
        created(&fixture, json!([task("Player", "coding")]))
            .await
            .len(),
        1
    );
    let full = refused(
        &fixture,
        "delegate",
        json!({"role": "coding", "account": "Lucky", "task": "Do it", "title": "More"}),
    )
    .await;
    assert!(full.contains("You can hand out 0 more"), "{full}");
}

#[tokio::test]
async fn roles_shows_a_members_record_of_three_tasks_or_more() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let before = ok(&fixture, "roles", json!({})).await;
    let lucky = &before["roles"][0]["members"][0];
    assert_eq!(lucky["name"], "Lucky");
    assert!(lucky.get("record").is_none(), "{lucky}");
    let class = lucky["profile"]["class"].as_str().unwrap().to_owned();
    let helper = fixture.helper;
    let at = Timestamp::now();
    fixture
        .store
        .call(move |store| {
            for (kind, times) in [("algorithm", 3), ("docs", 2)] {
                for first in 0..times {
                    store.add_team_outcome(&cm_store::TeamOutcomeDelta {
                        worker: cm_store::TeamWorkerRecord::Account(helper),
                        class: class.clone(),
                        kind: kind.into(),
                        is_accepted: true,
                        is_first_pass: first > 0,
                        rounds: if first > 0 { 1 } else { 2 },
                        seconds: 600,
                        at,
                    })?;
                }
            }
            Ok(())
        })
        .await
        .unwrap();
    let after = ok(&fixture, "roles", json!({})).await;
    assert_eq!(
        after["roles"][0]["members"][0]["record"],
        json!([{"kind": "algorithm", "firstPassPercent": 66, "tasks": 3}]),
        "docs has 2 tasks: not enough to count"
    );
    let testing = &after["roles"][1]["members"];
    assert_eq!(testing[0]["name"], "Lucky");
    assert!(
        testing[0].get("record").is_none(),
        "the testing role runs Lucky on another model: {testing}"
    );
    assert!(matches!(
        fixture.team.role_team(TEAM).await.unwrap().roles[1].members[0].worker,
        TeamMemberRef::Account(_)
    ));
}
