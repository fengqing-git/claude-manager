use crate::teams::tests::{at, role, team};
use crate::{Store, TeamGoalRecord};

fn goal(id: &str) -> TeamGoalRecord {
    TeamGoalRecord {
        id: id.to_owned(),
        team: "gaaaaa".to_owned(),
        title: "Ship the editor".to_owned(),
        folder: "/Users/a/repo".to_owned(),
        session: None,
        lead: None,
        state: "idle".to_owned(),
        is_archived: false,
        lead_changes: "[]".to_owned(),
        created_at: at(1),
        updated_at: at(1),
    }
}

fn store() -> Store {
    let mut store = Store::open_in_memory().unwrap();
    store
        .create_team(&team("gaaaaa", vec![role("lead", vec![])]))
        .unwrap();
    store.save_team_goal(&goal("oaaaaa")).unwrap();
    store.save_team_goal(&goal("obbbbb")).unwrap();
    store
}

#[test]
fn a_team_keeps_whether_its_lead_asks_before_landing() {
    let mut store = store();
    let mut record = store.team("gaaaaa").unwrap().unwrap();
    assert!(!record.ask_before_landing, "off for every team before");
    record.ask_before_landing = true;
    store.save_team(&record).unwrap();
    assert!(store.team("gaaaaa").unwrap().unwrap().ask_before_landing);
}

#[test]
fn a_pause_is_read_with_what_it_held() {
    let store = store();
    assert_eq!(store.team_pause().unwrap(), None);
    store
        .conn
        .execute("INSERT INTO team_pause (id, since) VALUES (1, 5)", [])
        .unwrap();
    let pause = store.team_pause().unwrap().unwrap();
    assert_eq!((pause.since, pause.held.len()), (at(5), 0));
}
