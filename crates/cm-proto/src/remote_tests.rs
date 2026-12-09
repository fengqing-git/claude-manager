use pretty_assertions::assert_eq;
use serde_json::json;

use super::*;

fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

fn phone() -> PairedPhone {
    PairedPhone {
        id: "5f0c3e9a-0b1d-4c2e-9f3a-7d6b5c4a3b2e".into(),
        name: PhoneName::new("Zoe 的 iPhone"),
        platform: PhonePlatform::Ios,
        app_version: "1.0.3".into(),
        paired_at: at("2026-11-20T09:00:00Z"),
        last_seen_at: at("2026-11-21T08:30:00Z"),
        is_online: true,
        is_connected: false,
        is_signed_out: false,
        can_send: true,
        can_answer: true,
        can_use_full_access: false,
        can_start_stop: false,
        can_use_terminal: false,
        has_terminal_app: false,
        is_unverified: false,
    }
}

fn notice() -> PhoneNotice {
    PhoneNotice {
        device: "0b9e4c1a-6f2d-4a8b-9c3e-1d2f3a4b5c6d".into(),
        kind: PhoneNoticeKind::NewPhone,
        name: Some(PhoneName::new("Zoe 的 Pixel")),
        phone: None,
        at: at("2026-11-21T10:01:00Z"),
    }
}

fn requested() -> PairingView {
    PairingView::Requested {
        name: PhoneName::new("Pixel of Zoe"),
        platform: PhonePlatform::Android,
        app_version: "1.0.3".into(),
        check: "482913".into(),
        expires_at: at("2026-11-21T10:02:00Z"),
    }
}

#[test]
fn status_has_the_documented_shape() {
    let status = RemoteStatus {
        is_enabled: true,
        link: RemoteLink {
            state: RemoteLinkState::Connected,
            retry_at: None,
            since: at("2026-11-21T10:00:00Z"),
            reason: None,
        },
        phones: vec![phone()],
        pairing: Some(requested()),
        is_keeping_awake: false,
        phone_limit: 5,
        notices: Vec::new(),
    };
    let wire = serde_json::to_value(&status).unwrap();
    assert_eq!(
        wire,
        json!({
            "isEnabled": true,
            "link": {"state": "connected", "since": "2026-11-21T10:00:00Z"},
            "phones": [{
                "id": "5f0c3e9a-0b1d-4c2e-9f3a-7d6b5c4a3b2e",
                "name": "Zoe 的 iPhone",
                "platform": "ios",
                "appVersion": "1.0.3",
                "pairedAt": "2026-11-20T09:00:00Z",
                "lastSeenAt": "2026-11-21T08:30:00Z",
                "isOnline": true,
                "isConnected": false,
                "isSignedOut": false,
                "canSend": true,
                "canAnswer": true,
                "canUseFullAccess": false,
                "canStartStop": false,
                "canUseTerminal": false,
                "hasTerminalApp": false,
            }],
            "pairing": {
                "state": "requested",
                "name": "Pixel of Zoe",
                "platform": "android",
                "appVersion": "1.0.3",
                "check": "482913",
                "expiresAt": "2026-11-21T10:02:00Z",
            },
            "isKeepingAwake": false,
            "phoneLimit": 5,
        })
    );
    assert_eq!(
        serde_json::from_value::<RemoteStatus>(wire).unwrap(),
        status
    );

    let off = RemoteStatus {
        is_enabled: false,
        link: RemoteLink {
            state: RemoteLinkState::Off,
            retry_at: None,
            since: at("2026-11-21T10:00:00Z"),
            reason: None,
        },
        phones: Vec::new(),
        pairing: None,
        is_keeping_awake: false,
        phone_limit: 5,
        notices: Vec::new(),
    };
    let wire = serde_json::to_value(&off).unwrap();
    assert!(wire.get("pairing").is_none(), "{wire}");
    assert_eq!(serde_json::from_value::<RemoteStatus>(wire).unwrap(), off);
}

#[test]
fn link_states_are_camel_case_and_say_when_they_retry() {
    let cases = [
        (RemoteLinkState::Off, "off"),
        (RemoteLinkState::Idle, "idle"),
        (RemoteLinkState::Connecting, "connecting"),
        (RemoteLinkState::Connected, "connected"),
        (RemoteLinkState::Retrying, "retrying"),
        (RemoteLinkState::Replaced, "replaced"),
        (RemoteLinkState::KeychainFailed, "keychainFailed"),
    ];
    for (state, name) in cases {
        assert_eq!(serde_json::to_value(state).unwrap(), json!(name));
        assert_eq!(
            serde_json::from_value::<RemoteLinkState>(json!(name)).unwrap(),
            state
        );
    }
    let retrying = RemoteLink {
        state: RemoteLinkState::Retrying,
        retry_at: Some(at("2026-11-21T10:00:10Z")),
        since: at("2026-11-21T10:00:00Z"),
        reason: Some(RemoteLinkReason::ServerBusy),
    };
    assert_eq!(
        serde_json::to_value(retrying).unwrap(),
        json!({
            "state": "retrying",
            "retryAt": "2026-11-21T10:00:10Z",
            "since": "2026-11-21T10:00:00Z",
            "reason": "serverBusy",
        })
    );
    for (reason, name) in [
        (RemoteLinkReason::SignedOut, "signedOut"),
        (RemoteLinkReason::NoPhones, "noPhones"),
        (RemoteLinkReason::Unreachable, "unreachable"),
        (RemoteLinkReason::ServerBusy, "serverBusy"),
        (RemoteLinkReason::DeviceLimit, "deviceLimit"),
        (RemoteLinkReason::Rejected, "rejected"),
        (RemoteLinkReason::PhoneRemoteOff, "phoneRemoteOff"),
    ] {
        assert_eq!(serde_json::to_value(reason).unwrap(), json!(name));
    }
    for (platform, name) in [
        (PhonePlatform::Ios, "ios"),
        (PhonePlatform::Android, "android"),
        (PhonePlatform::Other, "other"),
    ] {
        assert_eq!(serde_json::to_value(platform).unwrap(), json!(name));
    }
}

#[test]
fn pairing_views_are_tagged_by_state() {
    let cases = [
        (
            PairingView::Waiting {
                expires_at: at("2026-11-21T10:02:00Z"),
            },
            json!({"state": "waiting", "expiresAt": "2026-11-21T10:02:00Z"}),
        ),
        (
            PairingView::Paired {
                phone: "p1".into(),
                name: PhoneName::new("Zoe 的 iPhone"),
                is_unverified: false,
            },
            json!({"state": "paired", "phone": "p1", "name": "Zoe 的 iPhone"}),
        ),
        (
            PairingView::Paired {
                phone: "p1".into(),
                name: PhoneName::new("Zoe 的 iPhone"),
                is_unverified: true,
            },
            json!({"state": "paired", "phone": "p1", "name": "Zoe 的 iPhone", "isUnverified": true}),
        ),
        (PairingView::Refused, json!({"state": "refused"})),
        (PairingView::Expired, json!({"state": "expired"})),
        (PairingView::Conflict, json!({"state": "conflict"})),
    ];
    for (view, wire) in cases {
        assert_eq!(serde_json::to_value(&view).unwrap(), wire);
        assert_eq!(serde_json::from_value::<PairingView>(wire).unwrap(), view);
    }
}

#[test]
fn pairing_begins_with_the_qr_text_and_its_expiry() {
    let qr = PairingQr {
        qr: PairingQrText::new("CMI1:AEBAGBAF"),
        expires_at: at("2026-11-21T10:02:00Z"),
    };
    let wire = serde_json::to_value(&qr).unwrap();
    assert_eq!(
        wire,
        json!({"qr": "CMI1:AEBAGBAF", "expiresAt": "2026-11-21T10:02:00Z"})
    );
    let read: PairingQr = serde_json::from_value(wire).unwrap();
    assert_eq!(read.qr.expose(), "CMI1:AEBAGBAF");
    assert_eq!(read.expires_at, qr.expires_at);
}

#[test]
fn requests_have_the_documented_shape_and_refuse_unknown_fields() {
    let enabled: SetRemoteEnabled = serde_json::from_value(json!({"enabled": true})).unwrap();
    assert!(enabled.enabled);
    assert!(serde_json::from_value::<SetRemoteEnabled>(json!({})).is_err());
    let answer: AnswerPairing = serde_json::from_value(json!({"allow": false})).unwrap();
    assert!(!answer.allow && !answer.can_use_full_access);
    let both: AnswerPairing =
        serde_json::from_value(json!({"allow": true, "canUseFullAccess": true})).unwrap();
    assert!(both.allow && both.can_use_full_access);
    assert_eq!(
        serde_json::to_value(answer).unwrap(),
        json!({"allow": false})
    );
    assert!(
        serde_json::from_value::<AnswerPairing>(json!({"allow": true, "phone": "p1"})).is_err()
    );

    let rename: UpdatePairedPhone =
        serde_json::from_value(json!({"phone": "p1", "name": "Work phone"})).unwrap();
    assert_eq!(
        rename.name.as_ref().map(PhoneName::as_str),
        Some("Work phone")
    );
    assert_eq!(
        (
            rename.can_send,
            rename.can_answer,
            rename.can_use_full_access
        ),
        (None, None, None)
    );
    let switches = UpdatePairedPhone {
        phone: "p1".into(),
        name: None,
        can_send: Some(true),
        can_answer: Some(false),
        can_use_full_access: Some(true),
        can_start_stop: None,
        can_use_terminal: None,
    };
    assert_eq!(
        serde_json::to_value(&switches).unwrap(),
        json!({"phone": "p1", "canSend": true, "canAnswer": false, "canUseFullAccess": true})
    );
    assert!(
        serde_json::from_value::<UpdatePairedPhone>(json!({"phone": "p1", "canView": false}))
            .is_err()
    );
    let start_stop: UpdatePairedPhone =
        serde_json::from_value(json!({"phone": "p1", "canStartStop": true})).unwrap();
    assert_eq!(start_stop.can_start_stop, Some(true));
    let older: PairedPhone = serde_json::from_value({
        let mut value = serde_json::to_value(phone()).unwrap();
        value.as_object_mut().unwrap().remove("canStartStop");
        value
    })
    .unwrap();
    assert!(
        !older.can_start_stop,
        "a daemon from before it never had it on"
    );
    let terminal: UpdatePairedPhone =
        serde_json::from_value(json!({"phone": "p1", "canUseTerminal": false})).unwrap();
    assert_eq!(terminal.can_use_terminal, Some(false));
    let before_terminal: PairedPhone = serde_json::from_value({
        let mut value = serde_json::to_value(phone()).unwrap();
        let fields = value.as_object_mut().unwrap();
        fields.remove("canUseTerminal");
        fields.remove("hasTerminalApp");
        value
    })
    .unwrap();
    assert!(
        !before_terminal.can_use_terminal && !before_terminal.has_terminal_app,
        "a daemon from before the terminal never had it on, nor a phone that asked for it"
    );
    let end = PhoneTerminalTarget {
        phone: "p1".into(),
        host: "h1".into(),
    };
    assert_eq!(
        serde_json::to_value(&end).unwrap(),
        json!({"phone": "p1", "host": "h1"})
    );
    assert!(
        serde_json::from_value::<PhoneTerminalTarget>(json!({"phone": "p1"})).is_err(),
        "the host is named"
    );

    let remove: RemovePairedPhone =
        serde_json::from_value(json!({"phone": "p1", "signOut": true})).unwrap();
    assert!(remove.sign_out);
    let by_default: RemovePairedPhone = serde_json::from_value(json!({"phone": "p1"})).unwrap();
    assert!(by_default.sign_out);
    assert!(
        serde_json::from_value::<RemovePairedPhone>(json!({"phone": "p1", "lost": true})).is_err()
    );
    assert_eq!(
        serde_json::to_value(PairedPhoneRemoved {
            is_signed_out: true
        })
        .unwrap(),
        json!({"isSignedOut": true})
    );

    let query: RemoteActivityQuery = serde_json::from_value(json!({"phone": "p1"})).unwrap();
    assert_eq!(query.limit, None);
    assert_eq!(
        serde_json::to_value(&query).unwrap(),
        json!({"phone": "p1"})
    );
    assert!(
        serde_json::from_value::<RemoteActivityQuery>(json!({"phone": "p1", "before": 3})).is_err()
    );
}

#[test]
fn activity_names_the_conversation_but_carries_no_content() {
    let instance = InstanceId::generate();
    let entry = RemoteActivity {
        at: at("2026-11-21T10:05:00Z"),
        action: RemoteAction::FullAccess,
        instance: Some(instance),
        conversation: Some("0b9e4c1a-6f2d-4a8b-9c3e-1d2f3a4b5c6d".into()),
        outcome: RemoteOutcome::Refused,
        amount: None,
    };
    let wire = serde_json::to_value(&entry).unwrap();
    assert_eq!(
        wire,
        json!({
            "at": "2026-11-21T10:05:00Z",
            "action": "fullAccess",
            "instance": instance,
            "conversation": "0b9e4c1a-6f2d-4a8b-9c3e-1d2f3a4b5c6d",
            "outcome": "refused",
        })
    );
    assert_eq!(
        serde_json::from_value::<RemoteActivity>(wire).unwrap(),
        entry
    );
    let session = RemoteActivity {
        at: at("2026-11-21T10:00:00Z"),
        action: RemoteAction::SessionStarted,
        instance: None,
        conversation: None,
        outcome: RemoteOutcome::Succeeded,
        amount: None,
    };
    assert_eq!(
        serde_json::to_value(&session).unwrap(),
        json!({"at": "2026-11-21T10:00:00Z", "action": "sessionStarted", "outcome": "succeeded"})
    );
    let keys = RemoteActivity {
        action: RemoteAction::TerminalKeys,
        amount: Some(12),
        ..session
    };
    assert_eq!(
        serde_json::to_value(&keys).unwrap(),
        json!({"at": "2026-11-21T10:00:00Z", "action": "terminalKeys", "outcome": "succeeded",
            "amount": 12})
    );
}

#[test]
fn the_qr_text_and_phone_names_stay_out_of_debug_output() {
    let qr = PairingQr {
        qr: PairingQrText::new("CMI1:SECRETSECRET"),
        expires_at: at("2026-11-21T10:02:00Z"),
    };
    let debug = format!("{qr:?}");
    assert!(!debug.contains("SECRET"), "{debug}");
    assert!(debug.contains("expires_at"), "{debug}");

    let status = RemoteStatus {
        is_enabled: true,
        link: RemoteLink {
            state: RemoteLinkState::Connected,
            retry_at: None,
            since: at("2026-11-21T10:00:00Z"),
            reason: None,
        },
        phones: vec![phone()],
        pairing: Some(requested()),
        is_keeping_awake: true,
        phone_limit: 5,
        notices: vec![notice()],
    };
    let debug = format!("{status:?}");
    assert!(!debug.contains("Zoe"), "{debug}");
    assert!(!debug.contains("Pixel"), "{debug}");
    assert!(debug.contains("482913"), "{debug}");
    let rename = UpdatePairedPhone {
        phone: "p1".into(),
        name: Some(PhoneName::new("Zoe 的 iPhone")),
        can_send: None,
        can_answer: None,
        can_use_full_access: None,
        can_start_stop: None,
        can_use_terminal: None,
    };
    assert!(!format!("{rename:?}").contains("Zoe"));
}

#[test]
fn notices_name_the_device_and_appear_only_when_there_are_some() {
    let mut paired = notice();
    paired.kind = PhoneNoticeKind::SignOutFailed;
    paired.phone = Some("p1".into());
    paired.name = None;
    let wire = serde_json::to_value([notice(), paired.clone()]).unwrap();
    assert_eq!(
        wire,
        json!([
            {
                "device": "0b9e4c1a-6f2d-4a8b-9c3e-1d2f3a4b5c6d",
                "kind": "newPhone",
                "name": "Zoe 的 Pixel",
                "at": "2026-11-21T10:01:00Z",
            },
            {
                "device": "0b9e4c1a-6f2d-4a8b-9c3e-1d2f3a4b5c6d",
                "kind": "signOutFailed",
                "phone": "p1",
                "at": "2026-11-21T10:01:00Z",
            },
        ])
    );
    let read: Vec<PhoneNotice> = serde_json::from_value(wire).unwrap();
    assert_eq!(read, [notice(), paired]);

    let older = json!({
        "isEnabled": true,
        "link": {"state": "idle", "since": "2026-11-21T10:00:00Z"},
        "phones": [],
        "isKeepingAwake": false,
        "phoneLimit": 5,
    });
    let status: RemoteStatus = serde_json::from_value(older.clone()).unwrap();
    assert!(status.notices.is_empty());
    assert_eq!(status.link.reason, None);
    assert_eq!(serde_json::to_value(&status).unwrap(), older);

    let target: PhoneNoticeTarget = serde_json::from_value(json!({"device": "d1"})).unwrap();
    assert_eq!(target.device, "d1");
    assert!(serde_json::from_value::<PhoneNoticeTarget>(json!({})).is_err());
}

#[test]
fn limits_follow_the_design() {
    assert_eq!(MAX_PAIRED_PHONES, 5);
    assert_eq!(MAX_PHONE_NAME_BYTES, 64);
    assert_eq!(MAX_PHONE_APP_VERSION_BYTES, 32);
    assert_eq!(PAIRING_OFFER_LIFETIME, Duration::from_secs(120));
    assert_eq!(PAIRING_REQUEST_TIMEOUT, Duration::from_secs(120));
    assert_eq!(MAX_REMOTE_ACTIVITY, 50);
    assert_eq!(MAX_PHONE_NOTICES, 8);
}

#[test]
fn removing_a_phone_signs_it_out_unless_asked_not_to() {
    let removed: RemovePairedPhone = serde_json::from_str(r#"{"phone":"p1"}"#).unwrap();
    assert!(removed.sign_out);
    let kept: RemovePairedPhone =
        serde_json::from_str(r#"{"phone":"p1","signOut":false}"#).unwrap();
    assert!(!kept.sign_out);
}

#[test]
fn a_new_phone_notice_leaves_out_what_it_does_not_know() {
    let sign_in = PhoneNotice {
        device: "0f1e".to_owned(),
        kind: PhoneNoticeKind::NewPhone,
        name: None,
        phone: None,
        at: jiff::Timestamp::UNIX_EPOCH,
    };
    let json = serde_json::to_value(&sign_in).unwrap();
    assert_eq!(json["device"], "0f1e");
    assert_eq!(json["kind"], "newPhone");
    assert!(json.get("name").is_none());
    assert!(json.get("phone").is_none(), "not paired here");
}
