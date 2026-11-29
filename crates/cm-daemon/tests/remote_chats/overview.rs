//! The accounts overview says of each account what `computer.get` says of it: its picture's
//! version and why a phone's conversations cannot start now; its stream tells both as they
//! change, the engine switch included, so a phone words the overview and a new conversation
//! alike. An account waits for a sign-in at the computer only while its Claude Code asks for
//! one, not because no address was read.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cm_model::ChatEnginePreference;
use cm_proto::{InstanceTarget, LoginTarget, SetInstanceAvatar, SetupState, StartInstance, method};
use serde_json::{Value, json};

use crate::common::WAIT;
use crate::setup::{Computer, PhoneLink};

async fn listed(phone: &mut PhoneLink) -> Value {
    let described = phone
        .call("computer.get", json!({"chat": {"protocol": 1}}))
        .await
        .unwrap();
    described["accounts"][0].clone()
}

async fn row(phone: &mut PhoneLink) -> Value {
    let overview = phone.call("accounts.overview", json!({})).await.unwrap();
    overview["accounts"][0].clone()
}

fn picture() -> Vec<u8> {
    let picture = image::RgbaImage::from_fn(64, 64, |x, y| image::Rgba([x as u8, y as u8, 9, 255]));
    let mut bytes = std::io::Cursor::new(Vec::new());
    picture
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_overview_says_what_the_accounts_list_says_of_pictures_and_new_conversations() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let account = listed(&mut phone).await;
    // Watched first, then read, as a phone does.
    let watching = phone.call("accounts.watch", json!({})).await.unwrap();
    let subscription = watching["subscription"].as_u64().unwrap();
    let first = row(&mut phone).await;
    assert_eq!(first["id"], account["id"]);
    for field in ["avatar", "chatStartBlocked"] {
        assert!(first.get(field).is_none(), "{field}: {first}");
    }
    // The stream reads what it compares with as it opens, beside the phone's own reading.
    phone.idle(std::time::Duration::from_millis(500)).await;

    cm_daemon::testing::prefer_chat_engine(computer.data(), ChatEnginePreference::App).unwrap();
    let changed = phone
        .computer_event(subscription, |event| {
            event["kind"] == "changed" && event["account"]["chatStartBlocked"] == "engineOff"
        })
        .await;
    assert_eq!(changed["account"]["id"], account["id"]);
    assert_eq!(listed(&mut phone).await["chatStartBlocked"], "engineOff");
    assert_eq!(row(&mut phone).await["chatStartBlocked"], "engineOff");

    computer
        .served
        .run
        .client
        .call::<method::InstanceSetAvatar>(SetInstanceAvatar {
            instance: "Work".into(),
            image: STANDARD.encode(picture()),
            crop: None,
        })
        .await
        .unwrap();
    let pictured = phone
        .computer_event(subscription, |event| {
            event["kind"] == "changed" && event["account"].get("avatar").is_some()
        })
        .await;
    let version = pictured["account"]["avatar"].clone();
    assert_eq!(listed(&mut phone).await["avatar"], version);
    assert_eq!(row(&mut phone).await["avatar"], version);

    cm_daemon::testing::prefer_chat_engine(computer.data(), ChatEnginePreference::Daemon).unwrap();
    let back = phone
        .computer_event(subscription, |event| {
            event["kind"] == "changed" && event["account"].get("chatStartBlocked").is_none()
        })
        .await;
    assert_eq!(back["account"]["avatar"], version, "the rest as it was");
    assert!(listed(&mut phone).await.get("chatStartBlocked").is_none());
    computer.served.stop().await;
}

/// Starts the account and waits until Claude Code is set up in it.
async fn running(computer: &Computer) {
    let client = &computer.served.run.client;
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let view = client
            .call::<method::InstanceGet>(InstanceTarget {
                instance: "Work".into(),
            })
            .await
            .unwrap();
        if view.status.setup == Some(SetupState::Done) {
            return;
        }
        assert!(tokio::time::Instant::now() < deadline, "{:?}", view.status);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_account_waits_for_a_sign_in_only_while_its_claude_code_asks_for_one() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    running(&computer).await;
    let watching = phone.call("accounts.watch", json!({})).await.unwrap();
    let subscription = watching["subscription"].as_u64().unwrap();
    let first = row(&mut phone).await;
    assert_eq!(first["run"]["state"]["kind"], "running", "{first}");
    assert!(first.get("identity").is_none(), "no address read: {first}");
    assert!(
        first["run"].get("needsComputer").is_none(),
        "signed in with a key, say: {first}"
    );
    phone.idle(std::time::Duration::from_millis(500)).await;

    let id = first["id"].as_str().unwrap().parse().unwrap();
    assert_eq!(
        cm_daemon::testing::ask_to_sign_in(computer.data(), id),
        Some(true)
    );
    let asked = phone
        .computer_event(subscription, |event| {
            event["kind"] == "changed" && event["account"]["run"]["needsComputer"] == "signIn"
        })
        .await;
    assert_eq!(asked["account"]["id"], first["id"]);
    assert_eq!(row(&mut phone).await["run"]["needsComputer"], "signIn");

    let client = &computer.served.run.client;
    let pending = client
        .call::<method::SystemSnapshot>(())
        .await
        .unwrap()
        .logins;
    assert_eq!(pending.len(), 1);
    client
        .call::<method::LoginDismiss>(LoginTarget {
            request_id: pending[0].request_id,
        })
        .await
        .unwrap();
    let ended = phone
        .computer_event(subscription, |event| {
            event["kind"] == "changed" && event["account"]["run"].get("needsComputer").is_none()
        })
        .await;
    assert_eq!(ended["account"]["run"]["state"]["kind"], "running");
    assert!(row(&mut phone).await["run"].get("needsComputer").is_none());
    computer.served.stop().await;
}
