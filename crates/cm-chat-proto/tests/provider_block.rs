//! What is said of an agent that is neither Claude's nor Codex's, pinned to JSON, and to whom.

mod common;

use cm_chat_proto::desktop::DesktopPlanStatus;
use cm_chat_proto::{
    Capability, ChatEvent, ChatEventBody, ChatItem, ChatStatus, ItemBody, Provider, ProviderBlock,
    ProviderTrouble, RequestError, StartChat, notice,
};
use common::{INSTANCE, at, instance, pins};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

fn block() -> ProviderBlock {
    ProviderBlock {
        account: instance(),
        provider: Provider::Antigravity,
        problem: ProviderTrouble::Suspended,
    }
}

fn status() -> ChatStatus {
    serde_json::from_value(json!({ "state": "failed", "providerBlock": block() }))
        .expect("a status")
}

/// The phones there are, by what they know, and the desktop.
fn viewers() -> [Vec<Capability>; 4] {
    let phone = [Capability::V1, Capability::PHONE].concat();
    let with_codex = [&phone[..], &[Capability::Codex]].concat();
    let with_all = [&with_codex[..], &[Capability::Antigravity]].concat();
    let known = [Capability::Codex, Capability::Antigravity];
    let desktop = [Capability::V1, Capability::DESKTOP, &known].concat();
    [phone, with_codex, with_all, desktop]
}

#[test]
fn pins_what_keeps_an_agent_from_a_conversation() {
    for (problem, written) in [
        (ProviderTrouble::NotInstalled, "notInstalled"),
        (ProviderTrouble::SignedOut, "signedOut"),
        (ProviderTrouble::SignInEnded, "signInEnded"),
        (ProviderTrouble::KeyRefused, "keyRefused"),
        (ProviderTrouble::QuotaReached, "quotaReached"),
        (ProviderTrouble::Suspended, "suspended"),
        (ProviderTrouble::SettingsBroken, "settingsBroken"),
        (ProviderTrouble::FolderNotTrusted, "folderNotTrusted"),
        (ProviderTrouble::Failed, "failed"),
    ] {
        pins(
            &ProviderBlock { problem, ..block() },
            json!({ "account": INSTANCE, "provider": "antigravity", "problem": written }),
        );
    }
    let newer: ProviderBlock = serde_json::from_value(
        json!({ "account": INSTANCE, "provider": "later", "problem": { "kind": "banned" } }),
    )
    .expect("reads");
    assert_eq!(
        (newer.provider, newer.problem),
        (Provider::Unknown, ProviderTrouble::Unknown)
    );
    let odd: ChatStatus =
        serde_json::from_value(json!({ "state": "idle", "providerBlock": 3 })).expect("reads");
    assert_eq!(odd.provider_block, None);
}

#[test]
fn only_a_phone_that_knows_the_provider_is_told() {
    let sent = |granted: &[Capability]| {
        let mut told = ChatEvent {
            seq: 1,
            at: at(),
            body: ChatEventBody::StatusChanged { status: status() },
        };
        told.redact_for(granted);
        let ChatEventBody::StatusChanged { status } = told.body else {
            panic!("still a status")
        };
        status.provider_block.is_some()
    };
    assert_eq!(
        viewers().map(|granted| sent(&granted)),
        [false, false, true, false]
    );
    let of_none = ProviderBlock {
        provider: Provider::Unknown,
        ..block()
    };
    let mut status = status();
    status.provider_block = Some(Box::new(of_none));
    let [.., with_all, _] = viewers();
    let mut told = ChatEvent {
        seq: 1,
        at: at(),
        body: ChatEventBody::StatusChanged { status },
    };
    told.redact_for(&with_all);
    let written = serde_json::to_value(told).expect("serializes");
    assert!(!written.to_string().contains("providerBlock"), "{written}");
}

fn turn_error(kind: &str) -> ChatItem {
    let params = [
        (notice::KIND, kind),
        (notice::DETAIL, "Switched off for me@example.com."),
        (notice::PAGE, "https://example.com/appeal"),
    ];
    ChatItem {
        id: "turn-7".to_owned(),
        order: 1,
        at: at(),
        fallback: None,
        body: ItemBody::Notice {
            code: notice::TURN_ERROR.to_owned(),
            params: params
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
                .into(),
        },
    }
}

#[test]
fn why_a_provider_suspended_somebody_stays_on_the_computer() {
    let kept = |kind: &str, granted: &[Capability]| {
        let mut item = turn_error(kind);
        item.redact_for(granted);
        let ItemBody::Notice { params, .. } = item.body else {
            panic!("still a notice")
        };
        params.into_keys().collect::<Vec<_>>()
    };
    let all = [notice::DETAIL, notice::KIND, notice::PAGE];
    let [phone, with_codex, with_all, desktop] = viewers();
    for granted in [&phone, &with_codex, &with_all] {
        assert_eq!(kept(notice::SUSPENDED, granted), [notice::KIND]);
        assert_eq!(kept(notice::KEY_REFUSED, granted), all);
    }
    assert_eq!(kept(notice::SUSPENDED, &desktop), all);
}

fn start(more: Value) -> StartChat {
    let mut start = json!({
        "instance": INSTANCE, "folder": "/work", "key": "s-1", "text": "Fix it",
    });
    for (key, value) in more.as_object().expect("an object") {
        start[key] = value.clone();
    }
    serde_json::from_value(start).expect("a start")
}

#[test]
fn each_provider_needs_what_a_viewer_has_for_it() {
    for (provider, needed) in [
        (Provider::Claude, None),
        (Provider::Codex, Some(Capability::Codex)),
        (Provider::Antigravity, Some(Capability::Antigravity)),
        (Provider::Unknown, None),
    ] {
        assert_eq!(Capability::of(provider), needed);
    }
    let [phone, with_codex, with_all, _] = viewers();
    let may = |provider: &str, granted: &[Capability]| {
        start(json!({ "provider": provider }))
            .check_rights(granted)
            .is_ok()
    };
    for (provider, allowed) in [
        ("claude", [true, true, true]),
        ("codex", [false, true, true]),
        ("antigravity", [false, false, true]),
        ("later", [false, false, false]),
    ] {
        let told = [&phone, &with_codex, &with_all].map(|granted| may(provider, granted));
        assert_eq!(told, allowed, "{provider}");
    }
    let refused = start(json!({ "provider": "later" })).check_rights(&with_all);
    assert!(matches!(
        refused,
        Err(RequestError::Unsupported("provider"))
    ));
}

#[test]
fn only_a_tab_says_that_a_folder_is_trusted() {
    let trusting = start(json!({ "trustsFolder": true }));
    let written = serde_json::to_value(&trusting).expect("serializes");
    assert_eq!(written["trustsFolder"], true);
    let usual = serde_json::to_value(start(json!({}))).expect("serializes");
    assert_eq!(usual.get("trustsFolder"), None);

    let [.., with_all, desktop] = viewers();
    assert!(trusting.check_rights(&desktop).is_ok());
    assert!(trusting.check_rights(&with_all).is_err());
}

#[test]
fn a_step_may_be_left_out_or_fail() {
    pins(&DesktopPlanStatus::Skipped, json!("skipped"));
    pins(&DesktopPlanStatus::Failed, json!("failed"));
}
