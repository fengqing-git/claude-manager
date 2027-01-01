//! A conversation whose sign-in waits for the person at the computer: a phone is told which and
//! why, whose only masked, and what each of the account's sign-ins is.

use cm_daemon::testing::sign_ins;
use cm_instance::{CliLogin, PlaceSignIn, SignIns};
use cm_model::{ClaudeEngineSetting, InstanceId};
use cm_proto::{InstancePatch, UpdateInstance, method};
use serde_json::{Value, json};

use crate::common::WAIT;
use crate::setup::Computer;

const ADDRESSES: [&str; 2] = ["cli.person", "desk.person"];

fn place(email: &str) -> PlaceSignIn {
    PlaceSignIn {
        login: CliLogin::Stored,
        kind: None,
        key: None,
        email: Some(email.to_owned()),
        has_ended: false,
        organization: None,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sign_in_that_waits_for_the_person_is_named_to_a_phone() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let accounts = phone
        .call("computer.get", json!({"chat": {"protocol": 1}}))
        .await
        .unwrap();
    let account = accounts["accounts"][0]["id"].clone();
    let instance: InstanceId = serde_json::from_value(account.clone()).unwrap();
    let found = SignIns {
        cli: place("cli.person@example.com"),
        desktop: Some("desk.person@example.com".into()),
        ..SignIns::default()
    };
    sign_ins(computer.data(), instance, found).unwrap();
    let patch = UpdateInstance {
        id: instance,
        patch: InstancePatch {
            engine: Some(ClaudeEngineSetting::Desktop),
            ..InstancePatch::default()
        },
    };
    computer
        .served
        .app
        .call::<method::InstanceUpdate>(patch)
        .await
        .unwrap();
    let folders = phone
        .call("folder.list", json!({"account": account}))
        .await
        .unwrap();
    let start = json!({"account": account, "folder": folders["folders"][0]["id"],
        "key": "p-start", "text": "start from the phone"});
    let started = phone.call("chat.start", start).await;
    let started = started.unwrap_or_else(|error| panic!("{error:?}"));
    let opened = phone
        .call("chat.open", json!({"chat": started["chat"]}))
        .await
        .unwrap();
    let blocked = |status: &Value| {
        status["engineBlock"]["state"] == "needsAuthorization"
            && status["engineBlock"]["engine"] == "desktop"
            && status["engineBlock"]["account"] == account
            && status["engineBlock"]["identity"] == "d•••@example.com"
    };
    if !blocked(&opened["opened"]["status"]) {
        let stream = opened["subscription"].as_u64().unwrap();
        let said = phone.until(stream, |event| {
            event["kind"] == "statusChanged" && blocked(&event["status"])
        });
        tokio::time::timeout(WAIT, said)
            .await
            .expect("its status says what it waits for");
    }

    let detail = phone
        .call("account.detail", json!({"account": account}))
        .await
        .unwrap();
    let states: Vec<_> = detail["signIns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| (one["engine"].clone(), one["state"].clone()))
        .collect();
    assert_eq!(
        states,
        [
            (json!("cli"), json!("ready")),
            (json!("desktop"), json!("needsAuthorization")),
        ],
        "{detail}"
    );
    for said in &phone.heard {
        for address in ADDRESSES {
            assert!(!said.contains(address), "{said}");
        }
    }
    computer.served.stop().await;
}
