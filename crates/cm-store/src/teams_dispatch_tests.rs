use pretty_assertions::assert_eq;

use super::*;
use crate::teams::tests::{role, team};
use crate::{TeamDispatchRecord, TeamRecord};

#[test]
fn a_team_keeps_its_dispatch_policy_and_role_kinds() {
    let mut store = Store::open_in_memory().unwrap();
    let mut coding = role("coding", vec![]);
    coding.kinds = Some(vec!["algorithm".to_owned(), "backend".to_owned()]);
    let mut record = team("gaaaaa", vec![role("lead", vec![]), coding]);
    record.dispatch = TeamDispatchRecord {
        cost: "saving".to_owned(),
        allow_borrowing: false,
        cross_review: "all".to_owned(),
        lead_does_small: false,
        lead_max_minutes: 5,
        max_running: Some(8),
        daily_run_hours: Some(12),
        goal_max_tasks: Some(40),
    };
    store.create_team(&record).unwrap();
    let read = store.team("gaaaaa").unwrap().unwrap();
    assert_eq!(read.dispatch, record.dispatch);
    assert_eq!(read.roles[0].kinds, None);
    assert_eq!(read.roles[1].kinds, record.roles[1].kinds);
    let mut changed = read;
    changed.dispatch = TeamDispatchRecord::default();
    changed.roles[1].kinds = Some(Vec::new());
    store.save_team(&changed).unwrap();
    let read = store.team("gaaaaa").unwrap().unwrap();
    assert_eq!(read.dispatch, TeamDispatchRecord::default());
    assert_eq!(
        read.roles[1].kinds,
        Some(Vec::new()),
        "none is not the preset's"
    );
    let bad = TeamRecord {
        dispatch: TeamDispatchRecord {
            cost: "free".to_owned(),
            ..TeamDispatchRecord::default()
        },
        ..read
    };
    assert!(
        store.save_team(&bad).is_err(),
        "the schema bounds the words"
    );
}
