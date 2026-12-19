use cm_model::Preferences;
use cm_proto::SetCrossAccountConsent;
use jiff::Timestamp;
use tokio::sync::watch;
use uuid::Uuid;

use super::{Consents, change};

const ACME: Uuid = Uuid::from_u128(0x1111_1111_1111_4111_8111_1111_1111_1111);

fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

fn set(organization: Uuid, agreed: bool) -> SetCrossAccountConsent {
    SetCrossAccountConsent {
        organization,
        agreed,
    }
}

#[test]
fn agreeing_keeps_the_first_time_and_taking_it_back_forgets_it() {
    let mut preferences = Preferences::default();
    change(
        &mut preferences,
        set(ACME, true),
        at("2026-12-19T08:00:00Z"),
    );
    change(
        &mut preferences,
        set(ACME, true),
        at("2026-12-20T08:00:00Z"),
    );
    assert_eq!(preferences.cross_account_consents.len(), 1);
    assert_eq!(
        preferences.cross_account_consents[0].agreed_at,
        at("2026-12-19T08:00:00Z")
    );
    let other = Uuid::from_u128(2);
    change(
        &mut preferences,
        set(other, false),
        at("2026-12-20T08:00:00Z"),
    );
    assert!(preferences.has_cross_account_consent(ACME));
    change(
        &mut preferences,
        set(ACME, false),
        at("2026-12-20T08:00:00Z"),
    );
    assert!(preferences.cross_account_consents.is_empty());
}

#[test]
fn a_consent_taken_back_counts_at_once() {
    let (sender, receiver) = watch::channel(Preferences::default());
    let consents = Consents(receiver);
    assert!(!consents.has_agreed(ACME));
    let mut preferences = Preferences::default();
    change(&mut preferences, set(ACME, true), Timestamp::now());
    sender.send_replace(preferences.clone());
    assert!(consents.has_agreed(ACME));
    assert!(!consents.has_agreed(Uuid::from_u128(2)));
    change(&mut preferences, set(ACME, false), Timestamp::now());
    sender.send_replace(preferences);
    assert!(!consents.has_agreed(ACME));
}
