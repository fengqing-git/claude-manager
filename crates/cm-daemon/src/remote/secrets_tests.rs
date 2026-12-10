use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use cm_remote::{DeviceId, PushKey, PushKeys, StaticKeypair};
use jiff::Timestamp;

use super::*;
use crate::remote::switches::Switches;

fn paired(device: u8) -> PairedKeys {
    PairedKeys {
        device: DeviceId::from_bytes([device; 16]),
        public_key: StaticKeypair::generate().unwrap().public(),
        wire_floor: 1,
        protocol_floor: 1,
        push: PushKeys::new(PushKey::from_bytes(&[device; 32]).unwrap()),
        rotated_at: Timestamp::from_second(1_800_000_000).unwrap(),
        switches: Switches::NEW_PHONE,
        signed_in_for_pairing: false,
    }
}

#[test]
fn a_document_round_trips_with_every_key() {
    let mut pairings = Pairings::create("user-1".to_owned()).unwrap();
    let phone = Uuid::new_v4();
    let mut keys = paired(7);
    keys.push.offer().unwrap();
    pairings.phones.insert(phone, keys);
    let decoded = Pairings::decode(&pairings.encode().unwrap()).unwrap();
    assert_eq!(decoded.user_id, "user-1");
    assert_eq!(decoded.computer_id, pairings.computer_id);
    assert_eq!(decoded.identity.public(), pairings.identity.public());
    assert_eq!(*decoded.collapse_salt, *pairings.collapse_salt);
    let (id, restored) = decoded
        .phone_by_device(DeviceId::from_bytes([7; 16]))
        .unwrap();
    assert_eq!(id, phone);
    assert_eq!(restored.push.current().as_bytes(), &[7; 32]);
    let original = &pairings.phones[&phone];
    assert_eq!(
        restored.push.offered().unwrap().rotation,
        original.push.offered().unwrap().rotation
    );
    assert_eq!(restored.public_key, original.public_key);
    assert!(decoded.phone_by_key(&original.public_key).is_some());
}

#[test]
fn a_duplicate_changes_without_touching_the_original() {
    let mut pairings = Pairings::create("user-1".to_owned()).unwrap();
    pairings.phones.insert(Uuid::new_v4(), paired(1));
    let mut copy = pairings.duplicate().unwrap();
    copy.phones.clear();
    assert_eq!(pairings.phones.len(), 1);
}

#[test]
fn refuses_documents_it_did_not_write() {
    let pairings = Pairings::create("user-1".to_owned()).unwrap();
    let mut document: serde_json::Value =
        serde_json::from_slice(&pairings.encode().unwrap()).unwrap();
    for (field, value) in [
        ("v", serde_json::json!(3)),
        ("identity", serde_json::json!("short")),
        (
            "computerId",
            serde_json::json!(URL_SAFE_NO_PAD.encode([1u8; 15])),
        ),
        ("userId", serde_json::json!("")),
        ("extra", serde_json::json!(true)),
    ] {
        let mut changed = document.clone();
        changed[field] = value;
        let bytes = serde_json::to_vec(&changed).unwrap();
        assert!(Pairings::decode(&bytes).is_err(), "{field}");
    }
    let phones: serde_json::Map<String, serde_json::Value> = (0..6)
        .map(|_| {
            let mut one = Pairings::create("user-1".to_owned()).unwrap();
            let id = Uuid::new_v4();
            one.phones.insert(id, paired(2));
            let encoded: serde_json::Value =
                serde_json::from_slice(&one.encode().unwrap()).unwrap();
            (id.to_string(), encoded["phones"][id.to_string()].clone())
        })
        .collect();
    document["phones"] = serde_json::Value::Object(phones);
    let bytes = serde_json::to_vec(&document).unwrap();
    assert!(matches!(
        Pairings::decode(&bytes),
        Err(PairingsError::Invalid("number of phones"))
    ));
    assert!(Pairings::decode(b"not json").is_err());
}

#[test]
fn debug_and_errors_name_no_secret() {
    let mut pairings = Pairings::create("user-secret-id".to_owned()).unwrap();
    pairings.phones.insert(Uuid::new_v4(), paired(3));
    let identity = URL_SAFE_NO_PAD.encode(pairings.identity.private_bytes());
    let push = URL_SAFE_NO_PAD.encode([3u8; 32]);
    for printed in [
        format!("{pairings:?}"),
        format!("{:?}", pairings.phones.values().next().unwrap()),
    ] {
        assert!(!printed.contains(&identity));
        assert!(!printed.contains(&push));
        assert!(!printed.contains("user-secret-id"));
    }
    let mut document: serde_json::Value =
        serde_json::from_slice(&pairings.encode().unwrap()).unwrap();
    document["identity"] = serde_json::json!(format!("{identity}!"));
    let error = Pairings::decode(&serde_json::to_vec(&document).unwrap()).unwrap_err();
    assert!(!format!("{error:?} {error}").contains(&identity));
}

#[test]
fn the_switches_and_the_off_switch_round_trip_with_the_keys() {
    let mut pairings = Pairings::create("user-1".to_owned()).unwrap();
    pairings.is_off = true;
    let phone = Uuid::new_v4();
    let mut keys = paired(4);
    keys.switches = Switches {
        can_send: false,
        can_answer: true,
        can_full_access: true,
        can_start_stop: false,
        can_terminal: false,
    };
    keys.signed_in_for_pairing = true;
    pairings.phones.insert(phone, keys);
    let decoded = Pairings::decode(&pairings.encode().unwrap()).unwrap();
    assert!(decoded.is_off);
    assert_eq!(
        decoded.phones[&phone].switches,
        pairings.phones[&phone].switches
    );
    assert!(decoded.phones[&phone].signed_in_for_pairing);
    let document: serde_json::Value = serde_json::from_slice(&pairings.encode().unwrap()).unwrap();
    assert_eq!(document["v"], 2);
    assert_eq!(
        document["phones"][phone.to_string()]["switches"],
        serde_json::json!({"send": false, "answer": true, "fullAccess": true})
    );
}

/// The switch to start and stop accounts is written only while on, so that a daemon from before
/// it still reads a pairing that does not use it.
#[test]
fn the_switch_to_start_and_stop_is_kept_only_while_on() {
    let mut pairings = Pairings::create("user-1".to_owned()).unwrap();
    let phone = Uuid::new_v4();
    let mut keys = paired(6);
    keys.switches = Switches {
        can_start_stop: true,
        ..Switches::NEW_PHONE
    };
    pairings.phones.insert(phone, keys);
    let encoded = pairings.encode().unwrap();
    let document: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(
        document["phones"][phone.to_string()]["switches"]["startStop"],
        true
    );
    assert!(
        Pairings::decode(&encoded).unwrap().phones[&phone]
            .switches
            .can_start_stop
    );
    if let Some(keys) = pairings.phones.get_mut(&phone) {
        keys.switches = Switches::NEW_PHONE;
    }
    let document: serde_json::Value = serde_json::from_slice(&pairings.encode().unwrap()).unwrap();
    assert_eq!(
        document["phones"][phone.to_string()]["switches"],
        serde_json::json!({"send": true, "answer": true, "fullAccess": false})
    );
}

/// The terminal's switch too, so that a daemon from before it reads every pairing but the one
/// that has it on: that one it cannot read, rather than read it with less than it says.
#[test]
fn the_switch_for_the_terminal_is_kept_only_while_on() {
    let mut pairings = Pairings::create("user-1".to_owned()).unwrap();
    let phone = Uuid::new_v4();
    let mut keys = paired(7);
    keys.switches = Switches {
        can_full_access: true,
        can_terminal: true,
        ..Switches::NEW_PHONE
    };
    pairings.phones.insert(phone, keys);
    let encoded = pairings.encode().unwrap();
    let document: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(
        document["phones"][phone.to_string()]["switches"]["terminal"],
        true
    );
    assert!(
        Pairings::decode(&encoded).unwrap().phones[&phone]
            .switches
            .can_terminal
    );
    if let Some(keys) = pairings.phones.get_mut(&phone) {
        keys.switches.can_terminal = false;
    }
    let document: serde_json::Value = serde_json::from_slice(&pairings.encode().unwrap()).unwrap();
    assert!(
        document["phones"][phone.to_string()]["switches"]
            .get("terminal")
            .is_none()
    );
}

/// A document from before the switches were kept here grants sending only, whatever the
/// database says; a newer one without them is not one of ours.
#[test]
fn a_first_version_document_grants_no_more_than_sending() {
    let mut pairings = Pairings::create("user-1".to_owned()).unwrap();
    let phone = Uuid::new_v4();
    let mut keys = paired(5);
    keys.switches = Switches {
        can_send: true,
        can_answer: true,
        can_full_access: true,
        can_start_stop: true,
        can_terminal: true,
    };
    pairings.phones.insert(phone, keys);
    let mut document: serde_json::Value =
        serde_json::from_slice(&pairings.encode().unwrap()).unwrap();
    document["v"] = serde_json::json!(1);
    document["phones"][phone.to_string()]
        .as_object_mut()
        .unwrap()
        .remove("switches");
    let first = Pairings::decode(&serde_json::to_vec(&document).unwrap()).unwrap();
    assert_eq!(first.phones[&phone].switches, Switches::BEFORE_KEPT);
    assert!(!first.is_off);

    document["v"] = serde_json::json!(2);
    assert!(matches!(
        Pairings::decode(&serde_json::to_vec(&document).unwrap()),
        Err(PairingsError::Invalid("switches"))
    ));
    document["v"] = serde_json::json!(1);
    document["phones"][phone.to_string()]["switches"] =
        serde_json::json!({"send": true, "answer": true, "fullAccess": true});
    assert!(Pairings::decode(&serde_json::to_vec(&document).unwrap()).is_err());
}
