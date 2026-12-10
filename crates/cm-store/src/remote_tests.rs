use jiff::{SignedDuration, Timestamp};
use pretty_assertions::assert_eq;

use super::*;

const FIRST: &str = "00000000-0000-4000-8000-000000000001";
const SECOND: &str = "00000000-0000-4000-8000-000000000002";
const DEVICE: &str = "10000000-0000-4000-8000-000000000001";

fn phone(id: &str, paired_at: Timestamp) -> RemotePhoneRecord {
    RemotePhoneRecord {
        phone: id.to_owned(),
        device_id: DEVICE.to_owned(),
        name: "Zoe 的 iPhone".to_owned(),
        platform: "ios".to_owned(),
        app_version: "1.0.3".to_owned(),
        paired_at,
        confirmed_at: None,
        last_seen_at: paired_at,
        can_answer: true,
        can_full_access: false,
        can_start_stop: false,
        can_terminal: false,
        features: Vec::new(),
        notify_needs_you: true,
        notify_finished: true,
        notify_failed: true,
        notify_detailed: false,
        notify_quota_reached: true,
        notify_quota_restored: false,
        language: None,
        push_state: "unknown".to_owned(),
        is_signed_out: false,
    }
}

fn audit(phone: &str, action: &str, at: Timestamp) -> RemoteAuditRecord {
    RemoteAuditRecord {
        at,
        phone: Some(phone.to_owned()),
        action: action.to_owned(),
        instance: None,
        conversation: None,
        outcome: "succeeded".to_owned(),
        amount: None,
    }
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + seconds).unwrap()
}

#[test]
fn phones_come_back_in_pairing_order_and_replace_by_id() {
    let mut store = Store::open_in_memory().unwrap();
    store.save_remote_phone(&phone(SECOND, at(10))).unwrap();
    store.save_remote_phone(&phone(FIRST, at(20))).unwrap();
    let mut renamed = phone(SECOND, at(10));
    renamed.name = "Pixel".to_owned();
    renamed.confirmed_at = Some(at(11));
    renamed.can_full_access = true;
    store.save_remote_phone(&renamed).unwrap();

    let phones = store.remote_phones().unwrap();
    assert_eq!(phones, vec![renamed, phone(FIRST, at(20))]);
}

#[test]
fn refuses_rows_the_settings_could_not_show() {
    let mut store = Store::open_in_memory().unwrap();
    let mut long = phone(FIRST, at(0));
    long.name = "a".repeat(65);
    assert!(store.save_remote_phone(&long).is_err());
    let mut platform = phone(FIRST, at(0));
    platform.platform = "palm".to_owned();
    assert!(store.save_remote_phone(&platform).is_err());
    let mut empty = phone(FIRST, at(0));
    empty.name = String::new();
    assert!(store.save_remote_phone(&empty).is_err());
}

#[test]
fn last_seen_and_deletion_touch_only_the_named_phones() {
    let mut store = Store::open_in_memory().unwrap();
    store.save_remote_phone(&phone(FIRST, at(0))).unwrap();
    store.save_remote_phone(&phone(SECOND, at(1))).unwrap();
    store
        .set_remote_last_seen(&[(FIRST.to_owned(), at(50)), ("missing".to_owned(), at(60))])
        .unwrap();
    let phones = store.remote_phones().unwrap();
    assert_eq!(phones[0].last_seen_at, at(50));
    assert_eq!(phones[1].last_seen_at, at(1));

    assert!(store.delete_remote_phone(FIRST).unwrap());
    assert!(!store.delete_remote_phone(FIRST).unwrap());
    assert_eq!(store.remote_phones().unwrap().len(), 1);
}

#[test]
fn retaining_deletes_rows_without_a_pairing() {
    let mut store = Store::open_in_memory().unwrap();
    store.save_remote_phone(&phone(FIRST, at(0))).unwrap();
    store.save_remote_phone(&phone(SECOND, at(1))).unwrap();
    let deleted = store.retain_remote_phones(&[SECOND.to_owned()]).unwrap();
    assert_eq!(deleted, vec![FIRST.to_owned()]);
    let deleted = store.retain_remote_phones(&[]).unwrap();
    assert_eq!(deleted, vec![SECOND.to_owned()]);
    assert!(store.remote_phones().unwrap().is_empty());
}

#[test]
fn activity_is_newest_first_filtered_and_limited() {
    let mut store = Store::open_in_memory().unwrap();
    store
        .add_remote_audit(&audit(FIRST, "paired", at(0)))
        .unwrap();
    store
        .add_remote_audit(&audit(FIRST, "removed", at(1)))
        .unwrap();
    store
        .add_remote_audit(&audit(SECOND, "sessionStarted", at(2)))
        .unwrap();
    store
        .add_remote_audit(&audit(FIRST, "sessionStarted", at(3)))
        .unwrap();
    let actions = ["paired", "sessionStarted"];
    let activity = store.remote_activity(FIRST, &actions, 50).unwrap();
    assert_eq!(
        activity,
        vec![
            audit(FIRST, "sessionStarted", at(3)),
            audit(FIRST, "paired", at(0))
        ]
    );
    assert_eq!(store.remote_activity(FIRST, &actions, 1).unwrap().len(), 1);
    assert!(store.remote_activity(FIRST, &[], 50).unwrap().is_empty());
}

#[test]
fn the_audit_log_keeps_ninety_days() {
    let mut store = Store::open_in_memory().unwrap();
    store
        .add_remote_audit(&audit(FIRST, "paired", at(0)))
        .unwrap();
    let later = at(0)
        .checked_add(SignedDuration::from_hours(24 * REMOTE_AUDIT_DAYS))
        .unwrap()
        .checked_add(SignedDuration::from_secs(1))
        .unwrap();
    store
        .add_remote_audit(&audit(FIRST, "sessionStarted", later))
        .unwrap();
    let activity = store
        .remote_activity(FIRST, &["paired", "sessionStarted"], 50)
        .unwrap();
    assert_eq!(activity, vec![audit(FIRST, "sessionStarted", later)]);
}

#[test]
fn the_audit_log_keeps_the_newest_ten_thousand() {
    let mut store = Store::open_in_memory().unwrap();
    for second in 0..=i64::try_from(MAX_REMOTE_AUDIT).unwrap() {
        store
            .add_remote_audit(&audit(FIRST, "send", at(second)))
            .unwrap();
    }
    let count: i64 = store
        .conn
        .query_row("SELECT count(*) FROM remote_audit", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, i64::try_from(MAX_REMOTE_AUDIT).unwrap());
    let oldest = store
        .remote_activity(FIRST, &["send"], MAX_REMOTE_AUDIT)
        .unwrap();
    assert_eq!(oldest.last().unwrap().at, at(1));
}

#[test]
fn the_whole_log_shows_entries_without_a_phone_too() {
    let mut store = Store::open_in_memory().unwrap();
    let now = Timestamp::from_second(1_800_000_000).unwrap();
    store
        .add_remote_audit(&audit(FIRST, "paired", now))
        .unwrap();
    let mut anonymous = audit(FIRST, "qrShown", now + SignedDuration::from_secs(1));
    anonymous.phone = None;
    store.add_remote_audit(&anonymous).unwrap();
    let entries = store.remote_audit(&["paired", "qrShown"], 10).unwrap();
    let actions: Vec<_> = entries
        .iter()
        .map(|entry| (entry.action.as_str(), entry.phone.is_some()))
        .collect();
    assert_eq!(actions, [("qrShown", false), ("paired", true)]);
    assert_eq!(store.remote_audit(&["paired"], 10).unwrap().len(), 1);
    assert!(store.remote_audit(&[], 10).unwrap().is_empty());
}

#[test]
fn keeps_the_terminal_switch_the_features_asked_for_and_a_count() {
    let mut store = Store::open_in_memory().unwrap();
    let mut told = phone(FIRST, at(10));
    told.can_terminal = true;
    told.features = vec![
        "crew2".to_owned(),
        "chat terminal".to_owned(),
        String::new(),
        "chatTerminal".to_owned(),
    ];
    store.save_remote_phone(&told).unwrap();
    let kept = store.remote_phones().unwrap().remove(0);
    assert!(kept.can_terminal);
    assert_eq!(kept.features, ["crew2", "chatTerminal"], "plain words only");

    told.features = vec!["x".repeat(32); 20];
    store.save_remote_phone(&told).unwrap();
    let kept = store.remote_phones().unwrap().remove(0);
    assert_eq!(kept.features.len(), 7, "as many as fit");

    let mut pressed = audit(FIRST, "terminalKeys", at(20));
    pressed.amount = Some(17);
    store.add_remote_audit(&pressed).unwrap();
    store
        .add_remote_audit(&audit(FIRST, "terminalOpen", at(21)))
        .unwrap();
    let log = store
        .remote_activity(FIRST, &["terminalKeys", "terminalOpen"], 10)
        .unwrap();
    assert_eq!(log[0].amount, None);
    assert_eq!(log[1].amount, Some(17));
}
