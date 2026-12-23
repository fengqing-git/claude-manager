//! A phone, and an account whose Linux has no disk to start from. While the disk is on its way to
//! another place, or is not connected, nothing starts under the account, wherever it is asked
//! from: whoever wrote the first message still has it.

use std::path::PathBuf;

use cm_daemon::testing::{MovePoint, start_for_plugin, stop_moves_at};
use cm_model::InstanceId;
use cm_proto::{
    ChatHostState, DiskTarget, ErrorCode, InstanceState, InstanceTarget, MoveDisk, StopInstance,
    method,
};
use cm_remote::api::{ApiError, BusyReason};
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::accounts::account;
use crate::common::canonical;
use crate::doing::declare;
use crate::real_plugin::allow_full_access;
use crate::resumed::{ends, phone_starts, resume};
use crate::served::eventually;
use crate::setup::{Computer, PhoneLink};
use crate::support::commands_until;

const MESSAGE: &str = "start from the phone";

/// Another disk, which can be unplugged.
struct Disk {
    computer: TempDir,
}

impl Disk {
    fn new() -> Self {
        let disk = Self {
            computer: TempDir::new().unwrap(),
        };
        std::fs::create_dir(disk.mounted()).unwrap();
        disk
    }

    fn mounted(&self) -> PathBuf {
        canonical(self.computer.path()).join("Disk")
    }

    fn away(&self) -> PathBuf {
        canonical(self.computer.path()).join("not connected")
    }

    fn disconnect(&self) {
        std::fs::rename(self.mounted(), self.away()).unwrap();
    }

    fn connect(&self) {
        std::fs::rename(self.away(), self.mounted()).unwrap();
    }
}

async fn move_to(computer: &Computer, work: InstanceId, disk: &Disk) {
    let path = disk.mounted().to_str().unwrap().to_owned();
    computer
        .served
        .app
        .call::<method::InstanceMoveDisk>(MoveDisk {
            instance: work.to_string(),
            to: DiskTarget::Folder { path },
        })
        .await
        .unwrap();
}

async fn has_stopped(computer: &Computer, work: InstanceId) {
    eventually(|| async {
        let shown = computer
            .served
            .app
            .call::<method::InstanceGet>(InstanceTarget {
                instance: work.to_string(),
            });
        shown.await.unwrap().status.state == InstanceState::Stopped
    })
    .await;
}

/// The phone's `chat.start` in the account's folder.
pub async fn new_chat(phone: &mut PhoneLink) -> Value {
    let described = phone
        .call("computer.get", json!({"chat": {"protocol": 1}}))
        .await
        .unwrap();
    let account = described["accounts"][0]["id"].clone();
    let folders = phone
        .call("folder.list", json!({"account": account}))
        .await
        .unwrap();
    json!({"account": account, "folder": folders["folders"][0]["id"], "key": "p-start",
        "text": MESSAGE})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_starts_while_the_accounts_disk_moves_or_is_away() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let work = account(&computer.served.app, "Work").await;
    let start = new_chat(&mut phone).await;
    let tab = computer.served.run.host().await;
    let folder = canonical(computer.served.run.project.path());
    let disk = Disk::new();

    let gate = stop_moves_at(computer.data(), MovePoint::Waiting);
    move_to(&computer, work, &disk).await;
    gate.reached().await;
    let mut gate = Some(gate);
    let named = serde_json::from_value(start["account"].clone()).unwrap();
    for (code, told) in [
        (
            ErrorCode::DiskMoveInProgress,
            ApiError::Busy {
                reason: BusyReason::Unknown,
            },
        ),
        (
            ErrorCode::DiskMissing,
            ApiError::AccountStopped { account: named },
        ),
    ] {
        let refused = phone.call("chat.start", start.clone()).await;
        assert_eq!(refused.unwrap_err(), told);
        let refused = computer.served.start_in(&tab.id, json!({})).await;
        assert_eq!(refused.unwrap_err().code, code);
        let refused = start_for_plugin(computer.data(), work, folder.to_str().unwrap()).await;
        assert_eq!(refused.unwrap().unwrap_err().code, code);
        let hosts = computer.served.run.hosts().await;
        assert_eq!(hosts.len(), 1, "only the tab's own: {hosts:?}");

        // The disk moves on, and is unplugged once it is there.
        if let Some(gate) = gate.take() {
            gate.go_on();
            has_stopped(&computer, work).await;
            disk.disconnect();
        }
    }

    disk.connect();
    let started = phone.call("chat.start", start).await.unwrap();
    let host = started["host"].as_str().unwrap();
    let session = started["chat"]["session"].as_str().unwrap();
    computer.served.hello(host, 1, session).await;
    let commands = commands_until(&computer.served.run.bridge(host), |command| {
        command["type"] == "fill_prompt"
    })
    .await;
    assert_eq!(commands.last().unwrap()["text"], format!("{MESSAGE} "));
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_goes_on_from_a_conversation_while_the_accounts_disk_moves() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    allow_full_access(&computer, &phone).await;
    let work = account(&computer.served.app, "Work").await;
    let (_, chat) = phone_starts(&computer, &mut phone, None).await;
    declare(&mut phone).await;
    let opened = phone.call("chat.open", json!({"chat": chat})).await;
    let stream = opened.unwrap()["subscription"].as_u64().unwrap();
    ends(&computer, &mut phone, stream, 1).await;
    computer
        .served
        .app
        .call::<method::InstanceStop>(StopInstance {
            instance: work.to_string(),
            force: false,
        })
        .await
        .unwrap();
    has_stopped(&computer, work).await;
    // Only what an ended host kept can be taken up, and it ends a little after its account.
    eventually(|| async {
        let hosts = computer.served.run.hosts().await;
        let has_ended = |state| matches!(state, ChatHostState::Ended { .. });
        hosts.into_iter().all(|host| has_ended(host.state))
    })
    .await;

    let disk = Disk::new();
    let gate = stop_moves_at(computer.data(), MovePoint::Waiting);
    move_to(&computer, work, &disk).await;
    gate.reached().await;
    let copy = json!({"chat": chat, "key": "p-copy", "kind": "duplicate"});
    let answers = [
        phone.call("chat.branch", copy).await,
        phone
            .call("chat.resume", resume(&chat, "p-again", "go on"))
            .await,
    ];
    let reason = BusyReason::Unknown;
    assert_eq!(answers, [(); 2].map(|()| Err(ApiError::Busy { reason })));

    gate.go_on();
    has_stopped(&computer, work).await;
    let resumed = phone
        .call("chat.resume", resume(&chat, "p-again", "go on"))
        .await
        .unwrap();
    assert!(!resumed["sent"].is_null(), "{resumed}");
    computer.served.stop().await;
}
