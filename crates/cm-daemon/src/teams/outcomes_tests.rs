use cm_store::TeamWorkerRecord;
use jiff::SignedDuration;
use pretty_assertions::assert_eq;

use super::*;

fn now() -> Timestamp {
    Timestamp::from_second(1_800_000_000).unwrap()
}

/// A record of `tasks` outcomes of which `first_pass` were accepted at once, as of `days_ago`.
fn stored(tasks: i64, first_pass: i64, rounds: i64, days_ago: i64) -> TeamOutcomeRecord {
    let at = now()
        .checked_sub(SignedDuration::from_hours(24 * days_ago))
        .unwrap();
    TeamOutcomeRecord {
        worker: TeamWorkerRecord::Agent("a1".to_owned()),
        class: "gemini".to_owned(),
        kind: "algorithm".to_owned(),
        tasks: tasks * OUTCOME_UNIT,
        accepted: first_pass * OUTCOME_UNIT,
        first_pass: first_pass * OUTCOME_UNIT,
        rounds: rounds * OUTCOME_UNIT,
        seconds: first_pass * 1800,
        count: u32::try_from(tasks).unwrap(),
        decayed_at: at,
        updated_at: at,
    }
}

#[test]
fn three_clean_tasks_make_a_worker_able_to_do_a_kind_it_is_not_strong_at() {
    let record = Record::of(&stored(3, 3, 3, 0), now());
    assert_eq!(record.score(), 1000);
    assert_eq!(record.capability(NOT_STRONG), Some(656));
    assert!(record.is_capable(false));
    assert_eq!(record.first_pass_percent(), 100);
    assert_eq!(record.rounds_tenths, 10);
    assert_eq!(record.average_minutes, Some(30));

    let two = Record::of(&stored(2, 2, 2, 0), now());
    assert_eq!(two.capability(NOT_STRONG), None, "below the sample");
    assert!(!two.is_capable(false));
    assert!(two.is_capable(true), "strong is able whatever the record");
}

#[test]
fn failures_and_age_bring_the_capability_down() {
    let failed = Record::of(&stored(3, 0, 3, 0), now());
    assert_eq!(failed.score(), 300);
    assert_eq!(failed.capability(STRONG), Some(737));
    assert_eq!(failed.capability(NOT_STRONG), Some(393));
    assert!(!failed.is_capable(false));
    assert_eq!(failed.average_minutes, None);

    // A month on, the same three clean tasks weigh half, and no longer make it able.
    let old = Record::of(&stored(3, 3, 3, 30), now());
    assert_eq!(old.weight, 1500);
    assert_eq!(old.capability(NOT_STRONG), Some(576));
    assert!(!old.is_capable(false));

    let slow = Record::of(&stored(3, 1, 4, 0), now());
    assert_eq!(slow.first_pass_percent(), 33);
    assert_eq!(slow.rounds_tenths, 13);
    assert_eq!(slow.rounds_part, 750);
    assert_eq!(slow.score(), (7 * 333 + 3 * 750) / 10);
}

#[test]
fn a_stat_says_whether_the_worker_is_strong_by_its_class_or_the_persons_setting() {
    let record = stored(4, 3, 5, 0);
    let stat = stat_view(&record, None, now()).unwrap();
    assert_eq!(stat.worker, TeamMemberRef::Agent("a1".to_owned()));
    assert_eq!(
        (stat.class, stat.kind),
        (ProfileClass::Gemini, WorkKind::Algorithm)
    );
    assert_eq!(stat.tasks, 4);
    assert_eq!(stat.first_pass_percent, 75);
    assert!(!stat.is_strong, "Gemini's defaults leave algorithms out");
    assert_eq!(
        stat.capability,
        Record::of(&record, now()).capability(NOT_STRONG)
    );

    let custom = TeamProfileCustom {
        strengths: Some(vec![WorkKind::Algorithm]),
        cost: None,
    };
    let strong = stat_view(&record, Some(&custom), now()).unwrap();
    assert!(strong.is_strong && strong.is_capable);

    let unknown = TeamOutcomeRecord {
        kind: "juggling".to_owned(),
        ..record
    };
    assert_eq!(stat_view(&unknown, None, now()), None);
}
