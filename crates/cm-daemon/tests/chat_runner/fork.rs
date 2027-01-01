//! A fork and the conversation it came from, open at once on two hosts: each is its own, by id,
//! in the list, in `conversation.json` and for commands, the fork named in place by its own
//! `hello`; and [繼續] of a fork that never said `hello` forks again.

use std::time::Duration;

use cm_daemon::testing::{ChatProbe, ProbeEvent, ProbeLaunch};
use serde_json::{Value, json};

use crate::support::{NEXT, Run, SESSION, commands_until, contains, file_until, hello, open, send};

async fn kept(probe: &ChatProbe, enough: impl Fn(&[u8]) -> bool) -> Value {
    let bytes = file_until(&probe.folder().join("conversation.json"), enough).await;
    serde_json::from_slice(&bytes).unwrap()
}

async fn chat_of(run: &Run, host: &str) -> Option<String> {
    let hosts = run.hosts().await;
    let host = hosts.into_iter().find(|listed| listed.id == host)?;
    host.chat.map(|chat| chat.session)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fork_and_its_original_run_side_by_side_apart() {
    let run = Run::start().await;
    let first = run.host().await;
    let second = run.host().await;
    let mut original = run
        .chat(&first.id, ProbeLaunch::Resume(SESSION.into()))
        .await;
    open(&mut original).await;
    file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
    let mut fork = run
        .chat(&second.id, ProbeLaunch::Fork(SESSION.into()))
        .await;
    let mut fork_viewer = open(&mut fork).await;
    file_until(&run.ctl_file("claude-2.args"), |bytes| !bytes.is_empty()).await;

    // Before its `hello` the fork answers to a name of the daemon's, never the original's.
    let stand_in = fork.status().chat;
    assert_ne!(stand_in.session, SESSION);
    assert_eq!(original.status().chat.session, SESSION);
    assert_eq!(
        chat_of(&run, &second.id).await,
        Some(stand_in.session.clone())
    );
    assert_eq!(chat_of(&run, &first.id).await.as_deref(), Some(SESSION));
    let unnamed = kept(&fork, |bytes| contains(bytes, b"\"chats\"")).await;
    assert_eq!(unnamed["chats"], json!([]));
    assert_eq!(
        unnamed["start"],
        json!({"kind": "fork", "session": SESSION})
    );

    run.say(&first.id, &[hello(SESSION)]);
    run.say(&second.id, &[hello(NEXT)]);
    fork_viewer
        .until(&mut fork, |viewer| {
            viewer.others.iter().any(|event| {
                matches!(event, ProbeEvent::Named { stand_in: named, chat }
                    if *named == stand_in && chat.session == NEXT)
            })
        })
        .await;
    commands_until(&run.bridge(&first.id), |command| {
        command["type"] == "read_modes"
    })
    .await;
    commands_until(&run.bridge(&second.id), |command| {
        command["type"] == "read_modes"
    })
    .await;
    let named = fork.status();
    assert_eq!(named.chat.session, NEXT);
    assert!(
        named.chain.is_empty(),
        "the original is no part of the fork"
    );
    assert_eq!(original.status().chat.session, SESSION);
    assert!(original.status().chain.is_empty());
    assert_eq!(chat_of(&run, &second.id).await.as_deref(), Some(NEXT));
    assert_eq!(chat_of(&run, &first.id).await.as_deref(), Some(SESSION));
    assert_eq!(fork.desktop().await.unwrap().chat.session, NEXT);

    // Each takes what is sent to it alone; the stand-in and the original name nothing in the fork.
    let fork_chat = named.chat.clone();
    let original_chat = original.status().chat;
    assert!(
        fork.command(send(&fork_chat, "f1", "for the fork"), Vec::new())
            .await
            .is_ok()
    );
    for other in [&original_chat, &stand_in] {
        let refused = fork.command(send(other, "f2", "lost"), Vec::new()).await;
        assert!(refused.is_err(), "{refused:?}");
    }
    assert!(
        original
            .command(send(&original_chat, "o1", "for the original"), Vec::new())
            .await
            .is_ok()
    );
    let filled = |commands: &[Value]| -> Vec<String> {
        commands
            .iter()
            .filter(|command| command["type"] == "fill_prompt" && command["over"].is_null())
            .map(|command| command["text"].as_str().unwrap_or_default().to_owned())
            .collect()
    };
    let to_fork = commands_until(&run.bridge(&second.id), |command| {
        command["type"] == "fill_prompt"
    })
    .await;
    let to_original = commands_until(&run.bridge(&first.id), |command| {
        command["type"] == "fill_prompt"
    })
    .await;
    assert_eq!(filled(&to_fork), ["for the fork "]);
    assert_eq!(filled(&to_original), ["for the original "]);

    let named = kept(&fork, |bytes| contains(bytes, NEXT.as_bytes())).await;
    assert_eq!(named["chats"], json!([NEXT]), "its own id alone");
    let theirs = kept(&original, |bytes| contains(bytes, b"\"chats\"")).await;
    assert_eq!(theirs["chats"], json!([SESSION]));
    let mut heard = Vec::new();
    while let Ok(Some(event)) =
        tokio::time::timeout(Duration::from_millis(300), original.next_event()).await
    {
        heard.push(event);
    }
    assert!(
        !heard.iter().any(|event| matches!(
            event,
            ProbeEvent::Named { .. } | ProbeEvent::Succeeded { .. }
        )),
        "the original goes on as it was"
    );
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fork_kept_before_its_hello_forks_again() {
    let run = Run::start().await;
    let first = run.host().await;
    let fork = run.chat(&first.id, ProbeLaunch::Fork(SESSION.into())).await;
    file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
    let unnamed = kept(&fork, |bytes| contains(bytes, b"\"chats\"")).await;
    assert_eq!(unnamed["chats"], json!([]));
    fork.close().await;
    fork.finished().await;

    let second = run.host().await;
    let again = run
        .chat(&second.id, ProbeLaunch::Saved(first.id.clone()))
        .await;
    let args = file_until(&run.ctl_file("claude-2.args"), |bytes| !bytes.is_empty()).await;
    let args: Vec<String> = serde_json::from_slice(&args).unwrap();
    assert_eq!(
        args[args.len() - 3..],
        ["--resume", SESSION, "--fork-session"]
    );
    let status = again.status();
    assert_ne!(status.chat.session, SESSION);
    assert!(status.chain.is_empty());
    run.stop().await;
}
