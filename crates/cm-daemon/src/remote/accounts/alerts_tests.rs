use pretty_assertions::assert_eq;

use super::*;

fn at(minutes: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + minutes * 60).unwrap()
}

fn limited(kind: &str, observed: i64, until: i64) -> UsageWindow {
    UsageWindow {
        kind: kind.to_owned(),
        used_percent: Some(100),
        resets_at: Some(at(until)),
        is_limited: true,
        observed_at: at(observed),
        limited_until: at(until),
    }
}

fn room(kind: &str, observed: i64) -> UsageWindow {
    UsageWindow {
        is_limited: false,
        used_percent: Some(3),
        ..limited(kind, observed, 300)
    }
}

fn events(outcome: &Outcome) -> Vec<(&str, AlertEvent)> {
    outcome
        .alerts
        .iter()
        .map(|alert| (alert.kind.as_str(), alert.event))
        .collect()
}

#[test]
fn a_reached_limit_is_told_once_and_its_end_once() {
    let account = InstanceId::generate();
    let mut alerts = Alerts::default();
    let reached = alerts.observe(account, "Work", &[limited("five_hour", 0, 120)], at(1));
    assert_eq!(
        events(&reached),
        [("five_hour", AlertEvent::Reached { until: at(120) })]
    );
    assert_eq!(reached.alerts[0].name, "Work");
    assert_eq!(reached.records.len(), 1);
    let again = alerts.observe(account, "Work", &[limited("five_hour", 5, 120)], at(6));
    assert_eq!(
        again,
        Outcome::default(),
        "the same limit is not told twice"
    );
    // The window reset: its reading no longer counts.
    let back = alerts.observe(account, "Work", &[], at(121));
    assert_eq!(events(&back), [("five_hour", AlertEvent::Restored)]);
    assert_eq!(back.records[0].restored_at, Some(at(121)));
    assert_eq!(
        alerts.observe(account, "Work", &[], at(130)),
        Outcome::default()
    );
    // A later limit of the same window is news again.
    let next = alerts.observe(account, "Work", &[limited("five_hour", 300, 420)], at(300));
    assert_eq!(
        events(&next),
        [("five_hour", AlertEvent::Reached { until: at(420) })]
    );
}

#[test]
fn a_later_reading_with_room_ends_it_and_a_moved_reset_is_kept_quietly() {
    let account = InstanceId::generate();
    let mut alerts = Alerts::default();
    alerts.observe(account, "Work", &[limited("seven_day", 0, 5000)], at(0));
    let moved = alerts.observe(account, "Work", &[limited("seven_day", 10, 5100)], at(10));
    assert!(moved.alerts.is_empty());
    assert_eq!(moved.records[0].until, Some(at(5100)));
    let back = alerts.observe(account, "Work", &[room("seven_day", 20)], at(20));
    assert_eq!(events(&back), [("seven_day", AlertEvent::Restored)]);
}

#[test]
fn a_restart_repeats_nothing() {
    let account = InstanceId::generate();
    let mut before = Alerts::default();
    let reached = before.observe(account, "Work", &[limited("five_hour", 0, 120)], at(1));
    let mut after = Alerts::load(reached.records);
    assert_eq!(after.open(), [account]);
    assert_eq!(
        after.observe(account, "Work", &[limited("five_hour", 0, 120)], at(2)),
        Outcome::default()
    );
    let back = after.observe(account, "Work", &[], at(200));
    let mut once_more = Alerts::load(back.records);
    assert!(once_more.open().is_empty());
    assert_eq!(
        once_more.observe(account, "Work", &[], at(201)),
        Outcome::default()
    );
}

#[test]
fn an_old_limit_is_kept_without_news_and_its_end_is_still_told() {
    let account = InstanceId::generate();
    let mut alerts = Alerts::default();
    let stale = alerts.observe(account, "Work", &[limited("seven_day", 0, 9000)], at(120));
    assert!(stale.alerts.is_empty());
    assert_eq!(stale.records.len(), 1);
    let back = alerts.observe(account, "Work", &[], at(9001));
    assert_eq!(events(&back), [("seven_day", AlertEvent::Restored)]);
}

#[test]
fn each_window_and_each_account_stand_apart_and_odd_windows_say_nothing() {
    let (work, demo) = (InstanceId::generate(), InstanceId::generate());
    let mut alerts = Alerts::default();
    let both = alerts.observe(
        work,
        "Work",
        &[
            limited("five_hour", 0, 120),
            limited("seven_day_opus", 0, 5000),
            limited("spend_limit", 0, 5000),
        ],
        at(1),
    );
    assert_eq!(both.alerts.len(), 2);
    alerts.observe(demo, "Demo", &[limited("five_hour", 0, 60)], at(1));
    let one_back = alerts.observe(work, "Work", &[limited("seven_day_opus", 0, 5000)], at(2));
    assert_eq!(events(&one_back), [("five_hour", AlertEvent::Restored)]);
    assert_eq!(alerts.open(), {
        let mut open = vec![work, demo];
        open.sort();
        open
    });
    alerts.forget(demo);
    assert_eq!(alerts.open(), [work]);
}
