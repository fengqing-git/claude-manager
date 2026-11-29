use super::*;

#[test]
fn a_sign_in_keeps_only_its_first_character_and_domain() {
    assert_eq!(mask_email("work@example.com"), "w•••@example.com");
    assert_eq!(
        mask_email("  Zoe.Lin+cm@mail.example.org "),
        "Z•••@mail.example.org"
    );
    assert_eq!(mask_email("林@例子.台灣"), "林•••@例子.台灣");
    for odd in ["", "no-at-sign", "@example.com", "x@", "\u{7}@example.com"] {
        let masked = mask_email(odd);
        assert!(!masked.contains("no-at-sign"), "{odd:?}");
        assert!(
            masked.starts_with('•') || masked == "•••",
            "{odd:?} → {masked}"
        );
    }
    let long = format!("a@{}.com", "d".repeat(500));
    assert!(
        mask_email(&long).chars().count()
            <= 1 + 3 + 1 + super::super::limits::MAX_MASKED_DOMAIN_CHARS
    );
}

#[test]
fn the_requests_refuse_what_they_do_not_know() {
    assert!(GetOverview::parse(b"{}").is_ok());
    assert!(GetOverview::parse(br#"{"all":true}"#).is_err());
    assert!(WatchAccounts::parse(br#"{"every":1}"#).is_err());
    assert!(UnwatchAccounts::parse(b"{}").is_ok());
    let account = "8f6c2e4a-1b2c-4d5e-8f90-123456789abc";
    let detail = format!(r#"{{"account":"{account}"}}"#);
    assert!(GetAccountDetail::parse(detail.as_bytes()).is_ok());
    let stop = format!(r#"{{"account":"{account}","seen":{{"conversations":2,"sessions":5}}}}"#);
    let parsed = StopAccount::parse(stop.as_bytes()).unwrap();
    assert_eq!(
        parsed.seen,
        StopSeen {
            conversations: 2,
            sessions: 5
        }
    );
    let unseen = format!(r#"{{"account":"{account}"}}"#);
    assert!(
        StopAccount::parse(unseen.as_bytes()).is_err(),
        "a stop names what the person saw"
    );
    let forced = format!(
        r#"{{"account":"{account}","seen":{{"conversations":0,"sessions":0}},"force":true}}"#
    );
    assert!(StopAccount::parse(forced.as_bytes()).is_err());
    let negative =
        format!(r#"{{"account":"{account}","seen":{{"conversations":-1,"sessions":0}}}}"#);
    assert!(StopAccount::parse(negative.as_bytes()).is_err());
}

#[test]
fn a_stop_may_carry_a_key_of_the_usual_shape() {
    let account = "8f6c2e4a-1b2c-4d5e-8f90-123456789abc";
    let keyed = |key: &str| {
        format!(
            r#"{{"account":"{account}","seen":{{"conversations":0,"sessions":0}},"key":"{key}"}}"#
        )
    };
    let parsed = StopAccount::parse(keyed("stop-1_A").as_bytes()).unwrap();
    assert_eq!(parsed.key.as_deref(), Some("stop-1_A"));
    for bad in ["", "has space", "slash/", &"k".repeat(65)] {
        let refused = StopAccount::parse(keyed(bad).as_bytes()).unwrap_err();
        assert_eq!(
            refused.to_api_error(),
            super::super::error::ApiError::invalid("key"),
            "{bad:?}"
        );
    }
    let unkeyed = format!(r#"{{"account":"{account}","seen":{{"conversations":0,"sessions":0}}}}"#);
    assert_eq!(StopAccount::parse(unkeyed.as_bytes()).unwrap().key, None);
}

#[test]
fn a_newer_computers_parts_read_as_unknown() {
    let step: StartStep = serde_json::from_str(r#""warpingLinux""#).unwrap();
    assert_eq!(step, StartStep::Unknown);
    let task: ComputerTask = serde_json::from_str(r#""payTheBill""#).unwrap();
    assert_eq!(task, ComputerTask::Unknown);
    let stop: AccountStop = serde_json::from_str(r#"{"kind":"queued","at":1}"#).unwrap();
    assert_eq!(stop, AccountStop::Unknown);
    let event: AccountsEvent = serde_json::from_str(r#"{"kind":"merged"}"#).unwrap();
    assert_eq!(event, AccountsEvent::Unknown);
    let proxy: AccountProxy =
        serde_json::from_str(r#"{"name":"Tokyo","health":"melting"}"#).unwrap();
    assert_eq!(proxy.health, ProxyState::Unknown);
    assert!(!proxy.is_managed);
}

#[test]
fn an_identity_never_prints_its_address() {
    let identity = AccountIdentity {
        masked: "w•••@example.com".to_owned(),
    };
    assert_eq!(format!("{identity:?}"), "AccountIdentity(..)");
}
