//! A phone and a conversation that goes on in the account's Claude Desktop
//! (`conversations.continueInDesktop`): from when Claude Desktop is handed it until it leaves
//! it, the phone starts no second `claude` on it, and says why.

use std::time::Duration;

use cm_daemon::testing::{answer_in_linux, open_in_linux};
use cm_proto::DesktopAnswer;
use cm_remote::api::{ApiError, BusyReason};
use serde_json::{Value, json};

use crate::accounts::account;
use crate::claude_desktop::{self, hand, next_link, registered};
use crate::resumed::{no_claude, phone_starts, resume};
use crate::setup::Computer;
use crate::support::file_until;

/// The daemon looks every two seconds whether Claude Desktop's Claude Code has it.
const SEEN: Duration = Duration::from_secs(3);

fn in_use() -> Result<Value, ApiError> {
    Err(ApiError::Busy {
        reason: BusyReason::InUse,
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_starts_no_second_claude_on_what_claude_desktop_has() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let (_, chat) = phone_starts(&computer, &mut phone, None).await;
    let session = chat["session"].as_str().unwrap().to_owned();
    // The phone looks at it, so that it stays readable once it ended here.
    let opened = phone
        .call("chat.open", json!({"chat": chat}))
        .await
        .unwrap();
    let stream = opened["subscription"].as_u64().unwrap();
    let run = &computer.served.run;
    let data = run.daemon.paths.data_dir();
    let work = account(&run.client, "Work").await;
    let mut desktop = claude_desktop::open(&run.daemon, "Work", work).await;
    let said = json!({"outcome": "opened"}).to_string();
    answer_in_linux(data, work, &["mark"], "{}").unwrap();
    answer_in_linux(data, work, &["wait", &session], &said).unwrap();

    let taking = async {
        next_link(&mut desktop).await;
        phone
            .until(stream, |event| {
                event["kind"] == "statusChanged" && event["status"]["isLive"] == false
            })
            .await;
        let early = resume(&chat, "p-early", "go on");
        assert_eq!(phone.call("chat.resume", early).await, in_use());
    };
    let handing = hand(&computer.served.app, "Work", &session, true);
    let (answer, ()) = tokio::join!(handing, taking);
    assert_eq!(answer.unwrap(), DesktopAnswer::Opened);
    // Claude Desktop has it, and its Claude Code says so in Linux only a moment later.
    let soon = resume(&chat, "p-soon", "go on");
    assert_eq!(phone.call("chat.resume", soon).await, in_use());
    let theirs = registered(11, &session, "idle", true);
    open_in_linux(data, work, vec![theirs]).unwrap();
    tokio::time::sleep(SEEN).await;
    let late = resume(&chat, "p-late", "go on");
    assert_eq!(phone.call("chat.resume", late).await, in_use());
    no_claude(&computer, 2);

    // Closed there, it goes on from the phone.
    open_in_linux(data, work, Vec::new()).unwrap();
    let back = resume(&chat, "p-back", "go on");
    let resumed = phone.call("chat.resume", back).await.unwrap();
    assert_eq!(resumed["chat"], chat);
    file_until(&run.ctl_file("claude-2.args"), |bytes| !bytes.is_empty()).await;
    drop(desktop);
    computer.served.stop().await;
}
