use pretty_assertions::assert_eq;

use super::*;
use crate::teams::tests::{account, agent};

const DAY: i64 = DAY_MILLIS;

fn at_day(day: i64) -> Timestamp {
    Timestamp::from_millisecond(1_800_000_000_000 + day * DAY).unwrap()
}

fn outcome(worker: TeamWorkerRecord, day: i64, is_first_pass: bool) -> TeamOutcomeDelta {
    TeamOutcomeDelta {
        worker,
        class: "codex".to_owned(),
        kind: "algorithm".to_owned(),
        is_accepted: true,
        is_first_pass,
        rounds: if is_first_pass { 1 } else { 2 },
        seconds: 600,
        at: at_day(day),
    }
}

#[test]
fn an_outcome_weighs_half_after_thirty_days() {
    assert_eq!(decay(1000, 0), 1000);
    assert_eq!(decay(1000, 1), 977);
    assert_eq!(decay(1000, 15), 707);
    assert_eq!(decay(1000, 30), 500);
    assert_eq!(decay(1000, 45), 353);
    assert_eq!(decay(1000, 60), 250);
    assert_eq!(decay(1000, 6000), 0);
    assert_eq!(decay(0, 10), 0);
    assert_eq!(decay(1000, -3), 1000, "time going back decays nothing");
    // A day at a time, the rounding stays within a few thousandths of decaying at once.
    let stepwise = (0..30).fold(1_000_000, |value, _| decay(value, 1));
    assert!((stepwise - decay(1_000_000, 30)).abs() <= 30, "{stepwise}");
}

#[test]
fn a_record_decays_by_whole_days_and_keeps_the_rest_of_the_day() {
    let mut store = Store::open_in_memory().unwrap();
    agent(&mut store, "a1", "Codex");
    let worker = TeamWorkerRecord::Agent("a1".to_owned());
    assert!(
        store
            .add_team_outcome(&outcome(worker.clone(), 0, true))
            .unwrap()
    );
    let stored = store.team_outcomes().unwrap().remove(0);
    assert_eq!(
        (stored.tasks, stored.first_pass, stored.rounds),
        (1000, 1000, 1000)
    );
    assert_eq!(stored.decayed_at, at_day(0));

    // Not quite a day later nothing decays; 30½ days later it weighs half, as of day 30.
    let half_day = at_day(0)
        .checked_add(SignedDuration::from_hours(23))
        .unwrap();
    assert_eq!(stored.decayed_to(half_day), stored);
    let later = at_day(30)
        .checked_add(SignedDuration::from_hours(12))
        .unwrap();
    let decayed = stored.decayed_to(later);
    assert_eq!((decayed.tasks, decayed.seconds), (500, 300));
    assert_eq!(decayed.decayed_at, at_day(30));
    assert_eq!(decayed.count, 1, "the count never decays");

    // The second outcome is added to the decayed first one.
    assert!(store.add_team_outcome(&outcome(worker, 30, false)).unwrap());
    let both = store.team_outcomes().unwrap().remove(0);
    assert_eq!(both.tasks, 1500);
    assert_eq!(both.accepted, 1500);
    assert_eq!(both.first_pass, 500);
    assert_eq!(both.rounds, 500 + 2000);
    assert_eq!(both.seconds, 300 + 600);
    assert_eq!(both.count, 2);
    assert_eq!(both.updated_at, at_day(30));
}

#[test]
fn records_are_per_worker_class_and_kind() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    agent(&mut store, "a1", "Codex");
    let account_worker = TeamWorkerRecord::Account(work);
    store
        .add_team_outcome(&outcome(account_worker.clone(), 0, true))
        .unwrap();
    store
        .add_team_outcome(&TeamOutcomeDelta {
            class: "claude_sonnet".to_owned(),
            ..outcome(account_worker.clone(), 0, true)
        })
        .unwrap();
    store
        .add_team_outcome(&TeamOutcomeDelta {
            kind: "backend".to_owned(),
            is_accepted: false,
            is_first_pass: false,
            ..outcome(TeamWorkerRecord::Agent("a1".to_owned()), 0, false)
        })
        .unwrap();
    let records = store.team_outcomes().unwrap();
    let keys: Vec<_> = records
        .iter()
        .map(|record| {
            (
                record.worker.clone(),
                record.class.as_str(),
                record.kind.as_str(),
            )
        })
        .collect();
    assert_eq!(
        keys,
        [
            (account_worker.clone(), "claude_sonnet", "algorithm"),
            (account_worker, "codex", "algorithm"),
            (TeamWorkerRecord::Agent("a1".to_owned()), "codex", "backend"),
        ]
    );
    let failed = &records[2];
    assert_eq!(
        (failed.tasks, failed.accepted, failed.seconds),
        (1000, 0, 0)
    );
}

#[test]
fn a_record_goes_with_its_worker_and_after_half_a_year_unused() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    agent(&mut store, "a1", "Codex");
    agent(&mut store, "a2", "Gemini");
    store
        .add_team_outcome(&outcome(TeamWorkerRecord::Account(work), 0, true))
        .unwrap();
    store
        .add_team_outcome(&outcome(TeamWorkerRecord::Agent("a1".to_owned()), 0, true))
        .unwrap();
    assert!(
        !store
            .add_team_outcome(&outcome(
                TeamWorkerRecord::Agent("gone".to_owned()),
                0,
                true
            ))
            .unwrap(),
        "a worker that is not there gets no record"
    );
    store.remove_host_agent("a1").unwrap();
    store.delete_instance(work, false).unwrap();
    assert!(store.team_outcomes().unwrap().is_empty());

    store
        .add_team_outcome(&outcome(TeamWorkerRecord::Agent("a2".to_owned()), 0, true))
        .unwrap();
    let mut other = outcome(TeamWorkerRecord::Agent("a2".to_owned()), 181, true);
    other.kind = "backend".to_owned();
    store.add_team_outcome(&other).unwrap();
    let left: Vec<_> = store
        .team_outcomes()
        .unwrap()
        .into_iter()
        .map(|record| record.kind)
        .collect();
    assert_eq!(left, ["backend"], "the record unused for 181 days went");

    store.erase(&[], &[]).unwrap();
    assert!(store.team_outcomes().unwrap().is_empty());
}
