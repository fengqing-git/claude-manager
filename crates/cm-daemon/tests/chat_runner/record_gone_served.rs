//! A conversation Claude Code has no record of, taken up again through the chat service: one in
//! which nothing was said starts afresh as it first was, with what waited in it; of any other
//! the host says so, once Claude Code itself did about that very conversation.

use std::path::PathBuf;
use std::time::Duration;

use cm_proto::{ApiError, ChatHostRoleState};
use nix::sys::signal::{Signal, kill};
use serde_json::{Value, json};

use crate::served::{Served, eventually};
use crate::stop_served::pid_in;
use crate::support::{NEXT, SESSION, WAIT, contains, file_until};

/// The arguments of the `run`th Claude Code.
pub async fn args_of(served: &Served, run: u32) -> Vec<String> {
    let file = served.run.ctl_file(&format!("claude-{run}.args"));
    let args = file_until(&file, |bytes| !bytes.is_empty()).await;
    serde_json::from_slice(&args).unwrap()
}

fn kept_at(served: &Served, host: &str) -> PathBuf {
    let chats = served.run.daemon.paths.data_dir().join("chats");
    chats.join(host).join("conversation.json")
}

pub fn taking_up(session: &str) -> Value {
    json!({"resume": {"session": session, "isFork": false}})
}

/// The `run`th Claude Code says `words` instead of starting, and ends as one that failed.
async fn refuses(served: &Served, run: u32, words: &str) {
    args_of(served, run).await;
    let screen = served.run.ctl_file(&format!("screen-{run}"));
    eventually(|| async { screen.is_dir() }).await;
    let shown = format!("\x1b[H\x1b[2J{words}\r\n");
    served.run.screen(run, "a-refusal", &shown);
    tokio::time::sleep(Duration::from_millis(500)).await;
    std::fs::write(served.run.ctl_file(&format!("claude-{run}.exit")), "1").unwrap();
}

/// What the terminal of `host` says, once `enough` takes it.
pub async fn terminal_until(
    served: &Served,
    host: &str,
    enough: impl Fn(&ChatHostRoleState) -> bool,
) -> ChatHostRoleState {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let hosts = served.run.hosts().await;
        let found = hosts.iter().find(|listed| listed.id == host).unwrap();
        if let Some(terminal) = found.terminal.as_ref().filter(|role| enough(&role.state)) {
            return terminal.state.clone();
        }
        assert!(tokio::time::Instant::now() < deadline, "{found:#?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_in_which_nothing_was_said_starts_as_it_first_was() {
    let served = Served::start().await;
    let (first, started) = served
        .start_chat(json!({
            "mode": "plan", "effort": "high",
            "worktreeStart": {"name": "login", "base": "fresh"},
        }))
        .await;
    let session = started.chat.session.clone();
    served.hello(&first, 1, &session).await;
    let first_args = args_of(&served, 1).await;
    assert!(first_args.contains(&"--session-id".into()));
    file_until(&kept_at(&served, &first), |bytes| !bytes.is_empty()).await;

    let served = served.restart().await;
    let (_second, again) = served.start_chat(taking_up(&session)).await;
    assert_eq!(again.chat, started.chat, "the conversation its tab knows");
    assert_eq!(
        args_of(&served, 2).await,
        first_args,
        "there is no record to take up"
    );
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_never_started_keeps_what_waited_in_it() {
    let served = Served::start().await;
    let (first, started) = served.start_chat(json!({})).await;
    let send = json!({"kind": "send", "text": "once you are up"});
    served
        .command(&started.chat, "k0", send, None)
        .await
        .unwrap();
    let waits = |bytes: &[u8]| contains(bytes, b"\"k0\"");
    file_until(&kept_at(&served, &first), waits).await;

    let served = served.restart().await;
    let (second, _) = served.start_chat(taking_up(&started.chat.session)).await;
    let args = args_of(&served, 2).await;
    assert!(!args.contains(&"--resume".into()), "{args:?}");
    file_until(&kept_at(&served, &second), waits).await;
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_waited_moves_on_while_the_host_it_waited_in_still_ends() {
    let served = Served::start().await;
    let (first, started) = served.start_chat(json!({})).await;
    let send = json!({"kind": "send", "text": "once you are up"});
    served
        .command(&started.chat, "k0", send, None)
        .await
        .unwrap();
    let waits = |bytes: &[u8]| contains(bytes, b"\"k0\"");
    file_until(&kept_at(&served, &first), waits).await;

    // A bridge stopped in its tracks ends only once it is killed: until then its host runs on.
    let pid = served.run.bridge(&first).join("pid");
    file_until(&pid, |bytes| bytes.ends_with(b"\n")).await;
    kill(pid_in(&pid), Signal::SIGSTOP).unwrap();
    args_of(&served, 1).await;
    std::fs::write(served.run.ctl_file("claude-1.exit"), "1").unwrap();
    let second = served.run.host().await;
    let resume = taking_up(&started.chat.session);
    eventually(|| async { served.start_in(&second.id, resume.clone()).await.is_ok() }).await;
    file_until(&kept_at(&served, &second.id), waits).await;
    let left = std::fs::read(kept_at(&served, &first)).unwrap();
    assert!(!waits(&left), "it goes once");
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn its_host_says_so_once_claude_code_found_no_record_of_that_very_one() {
    let served = Served::start().await;
    let (host, _) = served.start_chat(taking_up(SESSION)).await;
    let words = |session: &str| format!("No conversation found with session ID: {session}");
    refuses(&served, 1, &words(SESSION)).await;
    let is_failed = |state: &ChatHostRoleState| matches!(state, ChatHostRoleState::Failed { .. });
    assert_eq!(
        terminal_until(&served, &host, is_failed).await,
        ChatHostRoleState::Failed {
            error: ApiError::not_found("conversation", SESSION)
        }
    );

    // Any other end stays what it was.
    let (other, _) = served.start_chat(taking_up(SESSION)).await;
    refuses(&served, 2, &words(NEXT)).await;
    let is_exited = |state: &ChatHostRoleState| matches!(state, ChatHostRoleState::Exited { .. });
    terminal_until(&served, &other, is_exited).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let hosts = served.run.hosts().await;
    let listed = hosts.iter().find(|listed| listed.id == other).unwrap();
    assert!(is_exited(&listed.terminal.as_ref().unwrap().state));
    served.stop().await;
}
