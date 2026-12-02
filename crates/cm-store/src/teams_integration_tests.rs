use super::*;
use crate::TeamGoalRecord;
use crate::teams::tests::{at, role, team};

const REPO: &str = "/Users/a/repo";

fn goal(id: &str, team: &str) -> TeamGoalRecord {
    TeamGoalRecord {
        id: id.to_owned(),
        team: team.to_owned(),
        title: "Ship the editor".to_owned(),
        folder: REPO.to_owned(),
        session: None,
        lead: None,
        state: "idle".to_owned(),
        is_archived: false,
        lead_changes: "[]".to_owned(),
        created_at: at(1),
        updated_at: at(1),
    }
}

fn store_with_goal() -> Store {
    let mut store = Store::open_in_memory().unwrap();
    store
        .create_team(&team("gaaaaa", vec![role("lead", vec![])]))
        .unwrap();
    store
        .create_team(&team("gbbbbb", vec![role("lead", vec![])]))
        .unwrap();
    store.save_team_goal(&goal("oaaaaa", "gaaaaa")).unwrap();
    store
}

fn integration(goal: &str) -> TeamIntegrationRecord {
    TeamIntegrationRecord {
        team: "gaaaaa".to_owned(),
        goal: goal.to_owned(),
        repository: REPO.to_owned(),
        branch: format!("cm/goal/{goal}"),
        base: "b".repeat(40),
        head: None,
        work_branch: Some("main".to_owned()),
        synced: Some("b".repeat(40)),
        worktree: None,
        state: "idle".to_owned(),
        problem: None,
        note: None,
        last_check: None,
        final_rounds: 0,
        landed: None,
        created_at: at(10),
        updated_at: at(10),
    }
}

#[test]
fn an_integration_belongs_to_its_goals_team_and_branch() {
    let mut store = store_with_goal();
    let not_its_team = TeamIntegrationRecord {
        team: "gbbbbb".to_owned(),
        ..integration("oaaaaa")
    };
    assert!(store.save_team_integration(&not_its_team).is_err());
    assert!(
        store.save_team_integration(&integration("ozzzzz")).is_err(),
        "no such goal"
    );
    for wrong in [
        TeamIntegrationRecord {
            branch: "main".to_owned(),
            ..integration("oaaaaa")
        },
        TeamIntegrationRecord {
            state: "lost".to_owned(),
            ..integration("oaaaaa")
        },
        TeamIntegrationRecord {
            base: "abc".to_owned(),
            ..integration("oaaaaa")
        },
        TeamIntegrationRecord {
            final_rounds: 4,
            ..integration("oaaaaa")
        },
    ] {
        assert!(store.save_team_integration(&wrong).is_err(), "{wrong:?}");
    }
}
