//! A conversation that said it started, though its account's Linux then found that its disk is not
//! there: a phone hears why it ended, without the name of the place.

use cm_daemon::testing::refuse_starts;
use cm_proto::ErrorCode;
use serde_json::{Value, json};

use crate::accounts::account;
use crate::common::WAIT;
use crate::disks::new_chat;
use crate::setup::Computer;

const PLACE: &str = "/Volumes/Holiday/Claude Manager Linux";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_could_not_start_says_why_and_names_no_place() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let work = account(&computer.served.app, "Work").await;
    let away = cm_proto::ApiError::new(ErrorCode::DiskMissing, format!("{PLACE} is away"))
        .with_param("account", "claude1")
        .with_param("path", PLACE)
        .with_param("reason", "not_connected");
    refuse_starts(computer.data(), work, away).unwrap();

    let start = new_chat(&mut phone).await;
    let started = phone.call("chat.start", start).await.unwrap();
    let opened = phone
        .call("chat.open", json!({"chat": started["chat"]}))
        .await
        .unwrap();
    let is_told = |status: &Value| {
        status["isLive"] == false
            && status["cannotSend"] == "notRunning"
            && status["cannotStart"] == "diskMissing"
    };
    if !is_told(&opened["opened"]["status"]) {
        let stream = opened["subscription"].as_u64().unwrap();
        let said = phone.until(stream, |event| {
            event["kind"] == "statusChanged" && is_told(&event["status"])
        });
        tokio::time::timeout(WAIT, said)
            .await
            .expect("its status says why it ended");
    }
    for said in &phone.heard {
        assert!(!said.contains("Holiday"), "{said}");
    }
    computer.served.stop().await;
}
