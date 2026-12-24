//! A phone goes on with a conversation the computer is just closing (`chat.resume`,
//! docs/daemon-chat/remote.md 手機接續): its message neither goes to the `claude` that is on its
//! way out, which would take it along, nor to another started beside that one, which would write
//! the same record. The phone waits until the first is gone, and its message goes to the next.

use std::time::Duration;

use cm_proto::{ChatHostTarget, ChatRecord, UpdateChatHost, method};
use cm_remote::api::{ApiError, Missing};
use nix::sys::signal::kill;
use nix::unistd::Pid;
use serde_json::{Value, json};

use crate::accounts::{account, record, synced};
use crate::common::canonical;
use crate::resumed::{args_of, flag, host_of, no_claude, resume};
use crate::served::eventually;
use crate::setup::Computer;
use crate::support::{WAIT, commands_until};

const CLOSED: &str = "5a4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

/// A tab at the computer in [`CLOSED`], whose `claude` ignores its terminal's hangup and so takes
/// two seconds to go: its host, and the conversation as a phone names it.
async fn slow_tab(computer: &Computer) -> (String, Value) {
    let run = &computer.served.run;
    synced(&run.client, account(&run.client, "Work").await).await;
    let library = run.daemon.home().join(".claude").join("projects");
    let folder = canonical(run.project.path()).to_str().unwrap().to_owned();
    record(&library, &folder, CLOSED, "cli");
    std::fs::write(run.ctl_file("claude-1.stubborn"), "").unwrap();
    let resumed = json!({"resume": {"session": CLOSED, "isFork": false}});
    let (host, started) = computer.served.start_chat(resumed).await;
    computer.served.hello(&host, 1, CLOSED).await;
    (host, serde_json::to_value(&started.chat).unwrap())
}

/// The app writes into the record of a closed tab that it closes, while its worktree goes.
async fn mark_closing(computer: &Computer, host: &str) {
    let hosts = computer.served.run.hosts().await;
    let held = hosts.iter().find(|listed| listed.id == host).unwrap();
    let record = json!({"v": 2, "tab": {"id": "t-closing", "order": 0, "title": "project",
        "isClosing": true}});
    let update = UpdateChatHost {
        host: host.into(),
        record: ChatRecord(record),
        revision: held.revision,
    };
    let app = &computer.served.app;
    app.call::<method::ChatHostUpdate>(update).await.unwrap();
}

async fn end(computer: &Computer, host: &str) {
    let target = ChatHostTarget { host: host.into() };
    let app = &computer.served.app;
    app.call::<method::ChatHostEnd>(target).await.unwrap();
}

/// The tab's window ends its `claude` and leaves; the daemon knows by then.
async fn window_ends_claude(computer: &Computer, host: &str) {
    let mut pane = computer.served.run.terminal(host).await;
    pane.control().close().await.unwrap();
    let left = async { while pane.next_event().await.is_some() {} };
    tokio::time::timeout(WAIT, left)
        .await
        .expect("the daemon lets the window go");
}

fn is_there(computer: &Computer, run: u32) -> bool {
    let pid = computer.served.run.ctl_file(&format!("claude-{run}.pid"));
    let pid = std::fs::read_to_string(pid).unwrap();
    kill(Pid::from_raw(pid.trim().parse().unwrap()), None).is_ok()
}

/// `resumed`, just answered, says that the conversation goes on in a second `claude`, which came
/// after the tab's was gone; the phone's message goes in there.
async fn goes_on_in_the_next(computer: &Computer, closed: &str, chat: &Value, resumed: &Value) {
    assert!(!is_there(computer, 1), "not beside the one on its way out");
    assert!(resumed.get("isJoined").is_none(), "{resumed}");
    assert_eq!(resumed["chat"], *chat, "{resumed}");
    assert_eq!(resumed["sent"]["outcome"], "queued", "{resumed}");
    let args = args_of(computer, 2).await;
    assert_eq!(flag(&args, "--resume").as_deref(), Some(CLOSED), "{args:?}");
    eventually(|| async { host_of(computer, CLOSED).await.id != closed }).await;
    let host = host_of(computer, CLOSED).await.id;
    computer.served.hello(&host, 2, CLOSED).await;
    commands_until(&computer.served.run.bridge(&host), |command| {
        command["type"] == "fill_prompt" && command["text"] == "carry on "
    })
    .await;
    no_claude(computer, 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_sent_as_the_tab_closes_goes_to_the_claude_after_the_one_that_goes() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let (tab, chat) = slow_tab(&computer).await;
    end(&computer, &tab).await;
    let resumed = phone
        .call("chat.resume", resume(&chat, "p-closed", "carry on"))
        .await
        .unwrap();
    goes_on_in_the_next(&computer, &tab, &chat, &resumed).await;
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tab_whose_worktree_goes_first_is_waited_for_until_its_host_ended() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let (tab, chat) = slow_tab(&computer).await;
    mark_closing(&computer, &tab).await;
    let worktree_goes = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        end(&computer, &tab).await;
    };
    let (resumed, ()) = tokio::join!(
        phone.call("chat.resume", resume(&chat, "p-marked", "carry on")),
        worktree_goes
    );
    goes_on_in_the_next(&computer, &tab, &chat, &resumed.unwrap()).await;
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_claude_its_window_ended_takes_no_message_and_is_waited_for() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let (tab, chat) = slow_tab(&computer).await;
    window_ends_claude(&computer, &tab).await;
    let send = json!({"chat": chat, "key": "p-late",
        "action": {"kind": "send", "text": "carry on"}});
    let refused = phone.call("chat.command", send).await;
    let what = Missing::Conversation;
    assert_eq!(refused, Err(ApiError::NotFound { what }));
    let resumed = phone
        .call("chat.resume", resume(&chat, "p-again", "carry on"))
        .await
        .unwrap();
    goes_on_in_the_next(&computer, &tab, &chat, &resumed).await;
    computer.served.stop().await;
}
