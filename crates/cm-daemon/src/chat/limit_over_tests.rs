use std::time::Duration;

use super::*;

const START: &str = "2026-12-23T00:00:00Z";

fn at(secs: i64) -> Timestamp {
    START.parse::<Timestamp>().unwrap() + SignedDuration::from_secs(secs)
}

fn until(resets_at: Option<Timestamp>) -> KeptMessages {
    KeptMessages {
        window: Some("five_hour".to_owned()),
        resets_at,
        count: 2,
    }
}

#[test]
fn says_once_that_the_limit_is_over() {
    let mut clock = LimitClock::default();
    let kept = until(Some(at(60)));
    assert!(clock.follow(Some(&kept), at(0)).is_some());
    assert!(!clock.take_over(at(59)));
    // Whatever else changes in the conversation meanwhile, and a little late.
    assert!(clock.follow(Some(&kept), at(70)).is_some());
    assert!(clock.take_over(at(70)));
    assert!(clock.follow(Some(&kept), at(71)).is_none());
    assert!(!clock.take_over(at(71)));
}

#[test]
fn waits_a_little_longer_than_the_limit() {
    let mut clock = LimitClock::default();
    let before = Instant::now();
    let due = clock.follow(Some(&until(Some(at(60)))), at(0)).unwrap();
    assert!(due >= before + Duration::from_secs(61));
    assert!(due < Instant::now() + Duration::from_secs(62));
}

#[test]
fn a_later_limit_takes_the_place_of_the_one_before() {
    let mut clock = LimitClock::default();
    clock.follow(Some(&until(Some(at(60)))), at(0));
    clock.follow(Some(&until(Some(at(600)))), at(30));
    assert!(!clock.take_over(at(61)));
    assert!(clock.take_over(at(600)));
}

#[test]
fn says_nothing_of_a_limit_left_another_way() {
    // The person sent what was kept, or took it back.
    let mut clock = LimitClock::default();
    clock.follow(Some(&until(Some(at(60)))), at(0));
    assert!(clock.follow(None, at(30)).is_none());
    assert!(!clock.take_over(at(61)));
    // `claude` started again with another sign-in: the end moved up to then.
    clock.follow(Some(&until(Some(at(60)))), at(0));
    assert!(clock.follow(Some(&until(Some(at(30)))), at(31)).is_none());
    assert!(!clock.take_over(at(61)));
    // Over before the daemon started, or its end was never told.
    let mut clock = LimitClock::default();
    assert!(clock.follow(Some(&until(Some(at(-1)))), at(0)).is_none());
    assert!(clock.follow(Some(&until(None)), at(0)).is_none());
    assert!(!clock.take_over(at(1)));
}

#[test]
fn an_end_past_what_a_clock_can_say_is_never() {
    let mut clock = LimitClock::default();
    clock.follow(Some(&until(Some(Timestamp::MAX))), at(0));
    assert!(!clock.take_over(at(60)));
}
