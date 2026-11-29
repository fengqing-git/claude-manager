use pretty_assertions::assert_eq;

use super::*;
use crate::TeamGoalRecord;
use crate::teams::tests::{at, role, team};

fn goal(id: &str, team: &str, created: i64) -> TeamGoalRecord {
    TeamGoalRecord {
        id: id.to_owned(),
        team: team.to_owned(),
        title: "Ship the editor".to_owned(),
        folder: "/repo".to_owned(),
        session: None,
        lead: None,
        state: "idle".to_owned(),
        is_archived: false,
        lead_changes: "[]".to_owned(),
        created_at: at(created),
        updated_at: at(created),
    }
}

fn cell(platform: &str, check: &str) -> TeamMatrixCellRecord {
    TeamMatrixCellRecord {
        platform: platform.to_owned(),
        check: check.to_owned(),
    }
}

fn result(platform: &str, check: &str, outcome: &str) -> TeamMatrixResultRecord {
    TeamMatrixResultRecord {
        platform: platform.to_owned(),
        check: check.to_owned(),
        outcome: outcome.to_owned(),
        exit_code: (outcome == "failed").then_some(1),
        output: "ok".to_owned(),
        commit: "c".repeat(40),
        started_at: at(5),
        ended_at: at(6),
    }
}

fn store_with_goals() -> Store {
    let mut store = Store::open_in_memory().unwrap();
    store
        .create_team(&team("gaaaaa", vec![role("lead", vec![])]))
        .unwrap();
    store
        .create_team(&team("gbbbbb", vec![role("lead", vec![])]))
        .unwrap();
    store.save_team_goal(&goal("oaaaaa", "gaaaaa", 2)).unwrap();
    store.save_team_goal(&goal("obbbbb", "gaaaaa", 1)).unwrap();
    store.save_team_goal(&goal("occccc", "gbbbbb", 1)).unwrap();
    store
}

#[test]
fn a_goal_keeps_its_cells_in_order_and_changing_them_clears_the_results() {
    let mut store = store_with_goals();
    assert_eq!(store.team_goal_matrix("oaaaaa").unwrap(), None);
    let cells = [
        cell("linux", "unit"),
        cell("mac", "e2e"),
        cell("linux", "e2e"),
    ];
    assert!(
        store
            .set_team_goal_matrix("oaaaaa", &cells, "leader", at(3))
            .unwrap()
    );
    store
        .save_team_matrix_results(
            "oaaaaa",
            &[
                result("linux", "unit", "passed"),
                result("mac", "e2e", "failed"),
                result("linux", "lint", "passed"),
            ],
        )
        .unwrap();
    let kept = store.team_goal_matrix("oaaaaa").unwrap().unwrap();
    assert_eq!(kept.team, "gaaaaa");
    assert_eq!(kept.cells, cells);
    assert_eq!(kept.set_by.as_deref(), Some("leader"));
    assert_eq!(kept.updated_at, Some(at(3)));
    let order: Vec<_> = kept
        .results
        .iter()
        .map(|result| (result.platform.as_str(), result.check.as_str()))
        .collect();
    assert_eq!(
        order,
        [("linux", "unit"), ("mac", "e2e"), ("linux", "lint")]
    );
    assert_eq!(kept.results[1].exit_code, Some(1));

    // The same cells again change nothing, results included.
    assert!(
        !store
            .set_team_goal_matrix("oaaaaa", &cells, "user", at(4))
            .unwrap()
    );
    assert_eq!(store.team_goal_matrix("oaaaaa").unwrap().unwrap(), kept);

    let fewer = [cell("mac", "e2e")];
    assert!(
        store
            .set_team_goal_matrix("oaaaaa", &fewer, "user", at(7))
            .unwrap()
    );
    let changed = store.team_goal_matrix("oaaaaa").unwrap().unwrap();
    assert_eq!(changed.cells, fewer);
    assert_eq!(changed.set_by.as_deref(), Some("user"));
    assert!(changed.results.is_empty(), "the old matrix's results went");

    assert!(
        store
            .set_team_goal_matrix("oaaaaa", &[], "user", at(8))
            .unwrap()
    );
    assert_eq!(store.team_goal_matrix("oaaaaa").unwrap(), None);
}

#[test]
fn a_teams_matrices_list_its_goals_with_one_oldest_first() {
    let mut store = store_with_goals();
    store
        .set_team_goal_matrix("oaaaaa", &[cell("linux", "unit")], "user", at(3))
        .unwrap();
    store
        .set_team_goal_matrix("obbbbb", &[cell("mac", "unit")], "user", at(3))
        .unwrap();
    store
        .set_team_goal_matrix("occccc", &[cell("mac", "unit")], "user", at(3))
        .unwrap();
    let goals: Vec<_> = store
        .team_goal_matrices("gaaaaa")
        .unwrap()
        .into_iter()
        .map(|matrix| matrix.goal)
        .collect();
    assert_eq!(goals, ["obbbbb", "oaaaaa"]);
    assert!(store.team_goal_matrices("gzzzzz").is_err());
}

#[test]
fn a_matrix_needs_its_goal_and_goes_with_it() {
    let mut store = store_with_goals();
    let missing = store
        .set_team_goal_matrix("ozzzzz", &[cell("linux", "unit")], "user", at(3))
        .unwrap_err();
    assert!(matches!(missing, StoreError::NotFound { what: "goal", .. }));
    assert!(
        store
            .save_team_matrix_results("ozzzzz", &[result("linux", "unit", "passed")])
            .is_err()
    );
    let too_many: Vec<_> = (0..17).map(|n| cell("linux", &format!("c{n}"))).collect();
    assert!(
        store
            .set_team_goal_matrix("oaaaaa", &too_many, "user", at(3))
            .is_err(),
        "at most 16 cells"
    );
    assert_eq!(store.team_goal_matrix("oaaaaa").unwrap(), None);

    store
        .set_team_goal_matrix("oaaaaa", &[cell("linux", "unit")], "user", at(3))
        .unwrap();
    store
        .save_team_matrix_results("oaaaaa", &[result("linux", "unit", "passed")])
        .unwrap();
    store.delete_team("gaaaaa").unwrap();
    assert_eq!(store.team_goal_matrix("oaaaaa").unwrap(), None);
    let leftovers: i64 = store
        .conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM team_goal_matrix) + \
             (SELECT COUNT(*) FROM team_matrix_results)",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(leftovers, 0);

    store
        .set_team_goal_matrix("occccc", &[cell("mac", "unit")], "user", at(3))
        .unwrap();
    store.erase(&[], &[]).unwrap();
    let left: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM team_goal_matrix", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(left, 0);
}

#[test]
fn each_cell_keeps_who_set_it() {
    let mut store = store_with_goals();
    assert!(store.team_goal_matrix_setters("oaaaaa").unwrap().is_empty());
    assert!(
        store
            .set_team_goal_matrix("oaaaaa", &[cell("linux", "unit")], "user", at(3))
            .unwrap()
    );
    assert!(
        store
            .set_team_goal_matrix_cells(
                "oaaaaa",
                &[
                    (cell("linux", "unit"), "user"),
                    (cell("mac", "e2e"), "leader")
                ],
                at(4),
            )
            .unwrap()
    );
    assert_eq!(
        store.team_goal_matrix_setters("oaaaaa").unwrap(),
        [
            (cell("linux", "unit"), "user".to_owned()),
            (cell("mac", "e2e"), "leader".to_owned()),
        ]
    );
    let kept = store.team_goal_matrix("oaaaaa").unwrap().unwrap();
    assert_eq!(kept.set_by.as_deref(), Some("leader"), "監工 set it last");
    assert!(
        !store
            .set_team_goal_matrix_cells(
                "oaaaaa",
                &[
                    (cell("linux", "unit"), "leader"),
                    (cell("mac", "e2e"), "leader")
                ],
                at(5),
            )
            .unwrap(),
        "the same cells change nothing"
    );
    assert_eq!(
        store.team_goal_matrix_setters("oaaaaa").unwrap()[0].1,
        "user"
    );
    assert!(
        store
            .set_team_goal_matrix(
                "oaaaaa",
                &[cell("mac", "e2e"), cell("linux", "unit")],
                "user",
                at(6),
            )
            .unwrap()
    );
    assert_eq!(
        store
            .team_goal_matrix("oaaaaa")
            .unwrap()
            .unwrap()
            .set_by
            .as_deref(),
        Some("user"),
        "the person set every cell"
    );
    assert!(
        store
            .set_team_goal_matrix_cells("ozzzzz", &[(cell("linux", "unit"), "user")], at(7))
            .is_err()
    );
}
