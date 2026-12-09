//! Phone remote control through the daemon's protocol (docs/daemon-chat/remote.md): the app's
//! `remote.*` methods against a relay and phone endpoints on a local port in front of the
//! in-process account server, with phones made of `cm_remote`'s phone side. Nothing leaves
//! this computer; secrets stay in memory.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

#[path = "remote/accounts.rs"]
mod accounts;
#[path = "remote/contract.rs"]
mod contract;
#[path = "remote/front.rs"]
mod front;
#[path = "remote/phone.rs"]
mod phone;

use std::sync::Arc;
use std::time::Duration;

use cm_client::{Client, ConnectOptions};
use cm_daemon::auth::fake::FakeAccountServer;
use cm_platform::{MemoryStore, SecretStore};
use cm_proto::method;
use cm_proto::{
    AnswerPairing, ClientKind, ErrorCode, PairingView, PhoneNoticeTarget, RemoteActivityQuery,
    RemoteLinkState, RemoteStatus, RemovePairedPhone, SetRemoteEnabled, UpdatePairedPhone,
};
use common::membership::{self, EMAIL};
use common::{TestDaemon, fast_timing};
use front::Front;
use phone::{NAME, Phone, Relay};
use tempfile::TempDir;

struct Setup {
    _server: FakeAccountServer,
    front: Front,
    _daemon: TestDaemon,
    secrets: Arc<MemoryStore>,
    client: Client,
    gui: Client,
}

async fn signed_in() -> Setup {
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    let front = Front::start(server.url()).await;
    let secrets = Arc::new(MemoryStore::new());
    let config = server.config_at(&front.url());
    let daemon = membership::daemon_with_config(
        TempDir::new().unwrap(),
        Arc::clone(&secrets),
        config,
        fast_timing(),
    )
    .await;
    let client = daemon.client().await;
    membership::sign_in(&client, &server, EMAIL).await;
    let gui = Client::connect(&ConnectOptions::existing(
        ClientKind::Gui,
        daemon.paths.socket(),
    ))
    .await
    .unwrap();
    Setup {
        _server: server,
        front,
        _daemon: daemon,
        secrets,
        client,
        gui,
    }
}

async fn status(client: &Client) -> RemoteStatus {
    client.call::<method::RemoteStatusGet>(()).await.unwrap()
}

async fn until(client: &Client, wanted: impl Fn(&RemoteStatus) -> bool) -> RemoteStatus {
    let deadline = tokio::time::Instant::now() + common::WAIT;
    loop {
        let status = status(client).await;
        if wanted(&status) {
            return status;
        }
        assert!(tokio::time::Instant::now() < deadline, "never: {status:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Turns phone remote control on and starts adding a phone: the QR text and the relay
/// socket the daemon opened for it.
async fn begin(setup: &mut Setup) -> (String, Relay) {
    let enabled = setup
        .gui
        .call::<method::RemoteSetEnabled>(SetRemoteEnabled { enabled: true })
        .await
        .unwrap();
    assert!(enabled.is_enabled);
    let refused = setup
        .client
        .call::<method::RemotePairBegin>(())
        .await
        .unwrap_err();
    assert_eq!(
        refused.code,
        ErrorCode::InvalidRequest,
        "only the app's windows get the QR code"
    );
    let qr = setup.gui.call::<method::RemotePairBegin>(()).await.unwrap();
    let upgraded = tokio::time::timeout(common::WAIT, setup.front.sockets.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(upgraded.authorization.starts_with("Bearer "));
    let mut relay = Relay {
        socket: upgraded.socket,
        computer: cm_remote::DeviceId::parse(&upgraded.device).unwrap(),
    };
    relay.hello().await;
    until(&setup.client, |status| {
        status.link.state == RemoteLinkState::Connected
    })
    .await;
    (qr.qr.expose().to_owned(), relay)
}

async fn pair(setup: &mut Setup, qr: &str, relay: &mut Relay, phone: &mut Phone) -> String {
    relay
        .deliver(phone.device, &phone.scan(qr, &setup.front.url()))
        .await;
    let reply = relay.next_data().await;
    phone.read_reply(&reply);
    let status = until(&setup.client, |status| {
        matches!(status.pairing, Some(PairingView::Requested { .. }))
    })
    .await;
    let Some(PairingView::Requested { check, .. }) = status.pairing else {
        panic!("requested: {:?}", status.pairing);
    };
    assert_eq!(check, phone.check(), "both ends show the same code");
    let refused = setup
        .client
        .call::<method::RemotePairAnswer>(AnswerPairing {
            allow: true,
            can_use_full_access: false,
        })
        .await
        .unwrap_err();
    assert_eq!(
        refused.code,
        ErrorCode::InvalidRequest,
        "only the app's windows answer"
    );
    let view = setup
        .gui
        .call::<method::RemotePairAnswer>(AnswerPairing {
            allow: true,
            can_use_full_access: false,
        })
        .await
        .unwrap();
    let PairingView::Paired {
        phone: id,
        name,
        is_unverified,
    } = view
    else {
        panic!("paired: {view:?}");
    };
    assert_eq!(name.as_str(), NAME);
    assert!(!is_unverified, "the simulated runtime verifies the person");
    let answer = relay.next_data().await;
    phone.finish_pairing(&answer);
    id
}

#[tokio::test]
async fn pairs_a_phone_serves_it_and_removes_it() {
    let mut setup = signed_in().await;
    assert_eq!(status(&setup.client).await.link.state, RemoteLinkState::Off);
    let (qr, mut relay) = begin(&mut setup).await;
    let prefs = setup.client.call::<method::PrefsGet>(()).await.unwrap();
    assert!(prefs.phone_remote);
    let mut phone = Phone::new(1);
    let id = pair(&mut setup, &qr, &mut relay, &mut phone).await;
    assert_eq!(setup.front.recorded().codes, 1);
    let described = phone::connect(&mut relay, &mut phone).await;
    let described: serde_json::Value =
        serde_json::from_slice(&described.result.expect("described")).unwrap();
    assert_eq!(described["chat"]["viewer"]["id"], format!("phone-{id}"));
    assert_eq!(described["chat"]["viewer"]["name"], NAME);
    let methods = described["methods"].as_array().unwrap();
    assert!(methods.iter().any(|name| name == "account.avatar"));
    let asked = phone.request(
        "account.avatar",
        r#"{"account":"0194e3a0-0000-7000-8000-00000000abcd"}"#,
    );
    relay.deliver(phone.device, &asked).await;
    let refused = loop {
        let payload = relay.next_data().await;
        if let Some(cm_remote::Received::Message(cm_remote::Message::Response(response))) =
            phone.receive(&payload)
        {
            break response.result.unwrap_err();
        }
    };
    assert_eq!(
        cm_remote::api::ApiError::from_remote(&refused),
        cm_remote::api::ApiError::NotFound {
            what: cm_remote::api::Missing::Account
        },
        "only an account the computer has"
    );
    let connected = until(&setup.client, |status| status.phones[0].is_connected).await;
    assert_eq!(connected.phones[0].id, id);
    assert_eq!(setup.front.recorded().deleted_codes, 1);

    let bad = setup
        .gui
        .call::<method::RemotePhoneSet>(UpdatePairedPhone {
            phone: id.clone(),
            name: Some(cm_proto::PhoneName::new(" spaced")),
            can_send: None,
            can_answer: None,
            can_use_full_access: None,
            can_start_stop: None,
            can_use_terminal: None,
        })
        .await
        .unwrap_err();
    assert_eq!(bad.code, ErrorCode::InvalidName);
    let unknown = setup
        .gui
        .call::<method::RemotePhoneSet>(UpdatePairedPhone {
            phone: "00000000-0000-4000-8000-000000000000".to_owned(),
            name: None,
            can_send: None,
            can_answer: Some(false),
            can_use_full_access: None,
            can_start_stop: None,
            can_use_terminal: None,
        })
        .await
        .unwrap_err();
    assert_eq!(unknown.code, ErrorCode::NotFound);
    let renamed = setup
        .gui
        .call::<method::RemotePhoneSet>(UpdatePairedPhone {
            phone: id.clone(),
            name: Some(cm_proto::PhoneName::new("Work phone")),
            can_send: None,
            can_answer: Some(false),
            can_use_full_access: None,
            can_start_stop: None,
            can_use_terminal: None,
        })
        .await
        .unwrap();
    assert_eq!(renamed.name.as_str(), "Work phone");
    assert!(!renamed.can_answer);
    // Full access builds on answering, which went off just now: both go on together.
    let full_access = |can_use_full_access: bool| UpdatePairedPhone {
        phone: id.clone(),
        name: None,
        can_send: None,
        can_answer: can_use_full_access.then_some(true),
        can_use_full_access: Some(can_use_full_access),
        can_start_stop: None,
        can_use_terminal: None,
    };
    let from_elsewhere = setup
        .client
        .call::<method::RemotePhoneSet>(full_access(true))
        .await
        .unwrap_err();
    assert_eq!(from_elsewhere.code, ErrorCode::InvalidRequest);
    let granted = setup
        .gui
        .call::<method::RemotePhoneSet>(full_access(true))
        .await
        .unwrap();
    assert!(granted.can_use_full_access && granted.can_answer);
    let not_from_elsewhere = setup
        .client
        .call::<method::RemotePhoneSet>(full_access(false))
        .await
        .unwrap_err();
    assert_eq!(not_from_elsewhere.code, ErrorCode::InvalidRequest);
    let taken_back = setup
        .gui
        .call::<method::RemotePhoneSet>(full_access(false))
        .await
        .unwrap();
    assert!(!taken_back.can_use_full_access);

    let too_many = setup
        .client
        .call::<method::RemoteActivityList>(RemoteActivityQuery {
            phone: id.clone(),
            limit: Some(51),
        })
        .await
        .unwrap_err();
    assert_eq!(too_many.code, ErrorCode::InvalidRequest);
    let activity = setup
        .client
        .call::<method::RemoteActivityList>(RemoteActivityQuery {
            phone: id.clone(),
            limit: None,
        })
        .await
        .unwrap();
    let actions: Vec<_> = activity.iter().map(|entry| entry.action).collect();
    assert_eq!(
        actions,
        [
            cm_proto::RemoteAction::SessionStarted,
            cm_proto::RemoteAction::Paired
        ]
    );

    let removed = setup
        .gui
        .call::<method::RemotePhoneRemove>(RemovePairedPhone {
            phone: id.clone(),
            sign_out: true,
        })
        .await
        .unwrap();
    assert!(removed.is_signed_out);
    assert_eq!(
        setup.front.recorded().removed_devices,
        [phone.device.to_string()]
    );
    let after = status(&setup.client).await;
    assert!(after.phones.is_empty());
    let again = setup
        .gui
        .call::<method::RemotePhoneRemove>(RemovePairedPhone {
            phone: id,
            sign_out: false,
        })
        .await
        .unwrap_err();
    assert_eq!(again.code, ErrorCode::NotFound);
}

#[tokio::test]
async fn signing_out_tells_the_phones_and_voids_the_pairings() {
    let mut setup = signed_in().await;
    let (qr, mut relay) = begin(&mut setup).await;
    let mut phone = Phone::new(1);
    pair(&mut setup, &qr, &mut relay, &mut phone).await;
    phone::connect(&mut relay, &mut phone).await;
    assert!(setup.secrets.pairings().unwrap().is_some());

    let client = setup.client.call::<method::AuthLogout>(());
    let (logout, frames) = tokio::join!(client, async {
        let mut frames = Vec::new();
        while let Some(frame) = relay.next().await {
            frames.push(frame);
        }
        frames
    });
    logout.unwrap();
    assert!(
        frames.contains(&(None, vec![0x05, 0x02])),
        "remote control off at the relay"
    );
    let parting = frames
        .iter()
        .filter_map(|(to, payload)| to.and(Some(payload)))
        .find_map(|payload| match phone.receive(payload) {
            Some(cm_remote::Received::Message(cm_remote::Message::Event(event))) => Some(event),
            _ => None,
        })
        .expect("a parting event");
    assert!(
        String::from_utf8(parting.body.to_vec())
            .unwrap()
            .contains("signingOut")
    );
    let status = until(&setup.client, |status| status.phones.is_empty()).await;
    assert_eq!(status.link.state, RemoteLinkState::Idle);
    assert!(setup.secrets.pairings().unwrap().is_none());
    let refused = setup
        .gui
        .call::<method::RemotePairBegin>(())
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::AuthRequired);
}

#[tokio::test]
async fn the_methods_refuse_what_they_document() {
    let setup = signed_in().await;
    let off = setup
        .gui
        .call::<method::RemotePairBegin>(())
        .await
        .unwrap_err();
    assert_eq!(off.code, ErrorCode::InvalidRequest);
    let nothing = setup
        .gui
        .call::<method::RemotePairAnswer>(AnswerPairing {
            allow: true,
            can_use_full_access: false,
        })
        .await
        .unwrap_err();
    assert_eq!(nothing.code, ErrorCode::NotFound);
    let unknown = setup
        .client
        .call::<method::RemoteActivityList>(RemoteActivityQuery {
            phone: "not-a-phone".to_owned(),
            limit: Some(1),
        })
        .await
        .unwrap_err();
    assert_eq!(unknown.code, ErrorCode::NotFound);
    setup
        .gui
        .call::<method::RemotePairCancel>(())
        .await
        .unwrap();
    setup
        .client
        .call::<method::RemoteReconnect>(())
        .await
        .unwrap();
    let status = setup
        .gui
        .call::<method::RemoteSetEnabled>(SetRemoteEnabled { enabled: true })
        .await
        .unwrap();
    assert_eq!(status.link.state, RemoteLinkState::Idle);
    assert_eq!(
        status.link.reason,
        Some(cm_proto::RemoteLinkReason::NoPhones)
    );
    assert_eq!(status.phone_limit, 5);
    let notice = PhoneNoticeTarget {
        device: "00000000-0000-4000-8000-000000000000".to_owned(),
    };
    let unknown = setup
        .gui
        .call::<method::RemotePhoneSignOut>(notice.clone())
        .await
        .unwrap_err();
    assert_eq!(unknown.code, ErrorCode::NotFound);
    assert!(setup.front.recorded().removed_devices.is_empty());
    let unknown = setup
        .gui
        .call::<method::RemoteNoticeDismiss>(notice)
        .await
        .unwrap_err();
    assert_eq!(unknown.code, ErrorCode::NotFound);
}

/// Scripts and the command line tool may look, and reconnect; changes are the app's.
#[tokio::test]
async fn only_the_app_s_windows_change_phone_remote_control() {
    let setup = signed_in().await;
    let phone = "00000000-0000-4000-8000-000000000000".to_owned();
    let notice = PhoneNoticeTarget {
        device: phone.clone(),
    };
    let cli = &setup.client;
    let refusals = [
        cli.call::<method::RemoteSetEnabled>(SetRemoteEnabled { enabled: true })
            .await
            .map(drop),
        cli.call::<method::RemotePairBegin>(()).await.map(drop),
        cli.call::<method::RemotePairCancel>(()).await.map(drop),
        cli.call::<method::RemotePairAnswer>(AnswerPairing {
            allow: false,
            can_use_full_access: false,
        })
        .await
        .map(drop),
        cli.call::<method::RemotePhoneSet>(UpdatePairedPhone {
            phone: phone.clone(),
            name: None,
            can_send: None,
            can_answer: None,
            can_use_full_access: Some(true),
            can_start_stop: None,
            can_use_terminal: None,
        })
        .await
        .map(drop),
        cli.call::<method::RemotePhoneRemove>(RemovePairedPhone {
            phone,
            sign_out: true,
        })
        .await
        .map(drop),
        cli.call::<method::RemoteNoticeDismiss>(notice.clone())
            .await
            .map(drop),
        cli.call::<method::RemotePhoneSignOut>(notice)
            .await
            .map(drop),
    ];
    for refusal in refusals {
        let error = refusal.unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest, "{error:?}");
        assert!(error.param("method").is_some(), "{error:?}");
    }
    assert!(!status(cli).await.is_enabled);
    cli.call::<method::RemoteReconnect>(()).await.unwrap();
}
