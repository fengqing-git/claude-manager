//! Full access starts `claude` again on the same conversation: in the session it writes, never
//! the one a fork came from, the old one's exit taken for the relaunch's and what waited sent
//! at the new `hello`; and the desktop's own controls wait for `hello`.

use cm_daemon::testing::{ProbeEvent, ProbeLaunch};
use cm_proto::chat::desktop::{DesktopAction, DesktopRefresh};
use cm_proto::chat::{
    ChatAction, ChatCommand, ChatCommandResult, ChatEventBody, ItemBody, PermissionModeId,
};
use serde_json::json;

use crate::support::{
    NEXT, Run, SESSION, commands_until, contains, event, file_until, hello, open, send,
};

fn full_access(chat: &cm_proto::chat::ChatRef) -> ChatCommand {
    ChatCommand {
        chat: chat.clone(),
        key: "full".into(),
        action: ChatAction::SetMode {
            mode: PermissionModeId::Bypass,
            confirm_dangerous: true,
        },
        viewer: None,
    }
}

async fn args_of(run: &Run, claude: u32) -> Vec<String> {
    let args = file_until(&run.ctl_file(&format!("claude-{claude}.args")), |bytes| {
        !bytes.is_empty()
    })
    .await;
    serde_json::from_slice(&args).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn full_access_starts_claude_again_and_the_conversation_goes_on() {
    let run = Run::start().await;
    let host = run.host().await;
    let mut probe = run
        .chat(&host.id, ProbeLaunch::Resume(SESSION.into()))
        .await;
    let viewer = open(&mut probe).await;
    let bridge = run.bridge(&host.id);
    args_of(&run, 1).await;
    let refresh = DesktopAction::Refresh {
        what: DesktopRefresh::Context,
    };
    assert!(
        probe.desktop_command("d1", refresh.clone()).await.is_err(),
        "nothing to ask before hello"
    );
    run.say(&host.id, &[hello(SESSION)]);
    commands_until(&bridge, |command| command["type"] == "read_modes").await;
    assert_eq!(
        probe.desktop_command("d2", refresh).await,
        Ok(ChatCommandResult::Done)
    );
    commands_until(&bridge, |command| command["type"] == "context").await;

    let chat = probe.status().chat;
    let switched = probe.command(full_access(&chat), Vec::new()).await;
    assert!(switched.is_ok(), "{switched:?}");
    assert_eq!(
        args_of(&run, 2).await,
        [
            "--plugin-dir",
            "/fake/plugin",
            "--settings",
            r#"{"skipDangerousModePermissionPrompt":true,"env":{"CM_RENDEZVOUS":"/fake/s.json"}}"#,
            "--effort",
            "high",
            "--dangerously-skip-permissions",
            "--resume",
            SESSION,
        ]
    );
    run.say(&host.id, &[hello(SESSION)]);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(probe.status().ended, None, "the conversation goes on");
    assert_eq!(probe.status().chat, chat);
    drop(viewer);
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fork_starts_again_in_its_own_session_never_the_one_it_came_from() {
    let run = Run::start().await;
    let host = run.host().await;
    let mut probe = run.chat(&host.id, ProbeLaunch::Fork(SESSION.into())).await;
    let mut viewer = open(&mut probe).await;
    let stand_in = probe.status().chat;
    assert_ne!(stand_in.session, SESSION, "never the session it came from");
    let bridge = run.bridge(&host.id);
    let args = args_of(&run, 1).await;
    assert_eq!(
        args[args.len() - 3..],
        ["--resume", SESSION, "--fork-session"]
    );

    // The fork's plugin names its own session: the conversation goes on under it in place,
    // and something is said in it.
    run.say(&host.id, &[hello(NEXT)]);
    viewer
        .until(&mut probe, |viewer| {
            viewer.others.iter().any(|event| {
                matches!(event, ProbeEvent::Named { stand_in: named, chat }
                    if *named == stand_in && chat.session == NEXT)
            })
        })
        .await;
    assert!(
        !viewer
            .others
            .iter()
            .any(|event| matches!(event, ProbeEvent::Succeeded { .. })),
        "nothing ended: no successor"
    );
    assert!(probe.status().chain.is_empty());
    let commands = commands_until(&bridge, |command| command["type"] == "read_title").await;
    let title = commands
        .iter()
        .find(|command| command["type"] == "read_title");
    assert_eq!(title.unwrap()["id"], NEXT, "the fork's own title");
    commands_until(&bridge, |command| command["type"] == "read_modes").await;
    let mut own = open(&mut probe).await;
    assert_eq!(own.chat.session, NEXT);
    run.say(
        &host.id,
        &[
            event(json!({"kind": "turn_start", "turn": "t1", "session": NEXT})),
            event(json!({"kind": "user", "text": "on my own", "origin": "prompt", "images": 0})),
            event(json!({"kind": "turn_end", "turn": "t1", "reason": "end_turn", "detail": ""})),
        ],
    );
    own.until(&mut probe, |viewer| {
        viewer.has(|body| {
            matches!(body, ChatEventBody::ItemAdded { item }
                if matches!(item.body, ItemBody::TurnEnd { .. }))
        })
    })
    .await;
    file_until(&probe.folder().join("conversation.json"), |bytes| {
        contains(bytes, format!(r#""resume":"{NEXT}""#).as_bytes())
    })
    .await;

    let chat = probe.status().chat;
    let switched = probe.command(full_access(&chat), Vec::new()).await;
    assert!(switched.is_ok(), "{switched:?}");
    let args = args_of(&run, 2).await;
    assert_eq!(args[args.len() - 2..], ["--resume", NEXT]);
    assert!(
        !args
            .iter()
            .any(|arg| arg == SESSION || arg == "--fork-session")
    );
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_relaunch_takes_the_old_exit_as_its_own_and_goes_on_at_the_new_hello() {
    let run = Run::start().await;
    let host = run.host().await;
    let mut probe = run
        .chat(&host.id, ProbeLaunch::Resume(SESSION.into()))
        .await;
    let mut viewer = open(&mut probe).await;
    let bridge = run.bridge(&host.id);
    args_of(&run, 1).await;
    run.say(&host.id, &[hello(SESSION)]);
    commands_until(&bridge, |command| command["type"] == "read_modes").await;
    let chat = probe.status().chat;
    let switched = probe.command(full_access(&chat), Vec::new()).await;
    assert!(switched.is_ok(), "{switched:?}");
    // What is sent meanwhile waits for the new `claude`.
    let sent = probe
        .command(send(&chat, "k1", "after the switch"), Vec::new())
        .await;
    assert!(
        matches!(sent, Ok(ChatCommandResult::Queued { .. })),
        "{sent:?}"
    );

    // The old `claude` was stopped and its exit taken for the relaunch's: a new one starts.
    let args = args_of(&run, 2).await;
    assert!(
        args.iter()
            .any(|arg| arg == "--dangerously-skip-permissions")
    );
    assert_eq!(probe.status().ended, None);
    run.say(&host.id, &[hello(SESSION)]);
    viewer
        .until(&mut probe, |viewer| {
            viewer.has(|body| {
                matches!(body, ChatEventBody::ControlsChanged { controls }
                    if controls.mode == Some(PermissionModeId::Bypass))
            })
        })
        .await;
    let commands = commands_until(&bridge, |command| command["type"] == "fill_prompt").await;
    assert_eq!(commands.last().unwrap()["text"], "after the switch ");
    assert!(
        !viewer.has(|body| matches!(
            body,
            ChatEventBody::Ended { .. } | ChatEventBody::Cleared { .. }
        )),
        "one log, never ended"
    );
    assert_eq!(probe.status().chat, chat);
    run.stop().await;
}
