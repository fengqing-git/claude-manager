//! From `chat.start` to the first turn: the bridge's program and `init`, `claude`'s arguments
//! (full access and the worktree a tab chose included), what follows `hello`, what is typed into
//! the terminal, and the events a viewer gets.

use cm_daemon::testing::ProbeLaunch;
use cm_proto::ErrorCode;
use cm_proto::chat::{ChatEndReason, ChatEventBody, ConversationState, ItemBody, PermissionModeId};
use serde_json::{Value, json};

use crate::served::Served;
use crate::support::{
    Run, SESSION, commands_until, contains, event, file_until, hello, kinds, open, send,
};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn starts_the_bridge_then_claude_and_types_only_what_the_engine_asks() {
    let run = Run::start().await;
    let host = run.host().await;
    let mut probe = run
        .chat_with(&host.id, ProbeLaunch::New(SESSION.into()), |setup| {
            setup.mode = Some(PermissionModeId::Plan);
            setup.model = Some("opus".into());
            setup.effort = Some("xhigh".into());
        })
        .await;
    let mut viewer = open(&mut probe).await;
    let bridge = run.bridge(&host.id);

    // The program, then `init` with the daemon's own token and the conversation to claim.
    // Over 100 KB: the bridge writes it in pieces, so only its line's end says it is whole.
    let program = file_until(&bridge.join("program.json"), |bytes| bytes.ends_with(b"\n")).await;
    let program: String = serde_json::from_slice(&program).unwrap();
    assert!(program.contains("def main():") && program.len() > 100_000);
    let init = file_until(&bridge.join("init.json"), |bytes| bytes.ends_with(b"\n")).await;
    let init: Value = serde_json::from_slice(&init).unwrap();
    assert_eq!(init["type"], "init");
    assert_eq!(init["claim"], SESSION);
    let token = init["token"].as_str().unwrap();
    assert!(token.len() == 64 && token.bytes().all(|byte| byte.is_ascii_hexdigit()));
    assert_eq!(init["session"].as_str().unwrap().len(), 32);
    assert_eq!(init["files"].as_object().unwrap().len(), 24);

    // `ready` started `claude` with the public flags alone.
    let args = file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
    let args: Vec<String> = serde_json::from_slice(&args).unwrap();
    assert_eq!(
        args,
        [
            "--plugin-dir",
            "/fake/plugin",
            "--settings",
            r#"{"env":{"CM_RENDEZVOUS":"/fake/s.json"}}"#,
            "--model",
            "opus",
            "--effort",
            "xhigh",
            "--permission-mode",
            "plan",
            "--session-id",
            SESSION,
        ]
    );
    assert!(!host.id.is_empty());
    let listed = run.hosts().await;
    let held = listed.iter().find(|listed| listed.id == host.id).unwrap();
    assert_eq!(held.engine, cm_model::ChatEngine::Daemon);
    assert_eq!(held.chat.as_ref().unwrap().session, SESSION);

    // `hello`: the chat view, the title, and what the session offers.
    run.say(&host.id, &[hello(SESSION)]);
    let commands = commands_until(&bridge, |command| command["type"] == "read_modes").await;
    assert_eq!(
        kinds(&commands),
        [
            "view",
            "read_title",
            "usage",
            "list_commands",
            "list_models",
            "read_modes"
        ]
    );
    assert_eq!(commands[0]["view"], "chat");
    assert_eq!(commands[1]["id"], SESSION);

    // Reading `/model` once: pasted, Enter, its dialog read off the screen, then Esc.
    let input = run.ctl_file("claude-1.input");
    let typed = file_until(&input, |bytes| bytes.ends_with(b"\r\x1b")).await;
    assert_eq!(typed, b"\x1b[200~/model\x1b[201~\r\x1b");
    run.say(
        &host.id,
        &[event(
            json!({"kind": "command_output", "name": "model", "args": "", "text": ""}),
        )],
    );
    viewer
        .until(&mut probe, |viewer| {
            viewer.has(|body| {
                matches!(body, ChatEventBody::ControlsChanged { controls }
                if controls.models.iter().any(|model| model.id == "sonnet"))
            })
        })
        .await;

    // A message goes in through the plugin's box, then Enter.
    let chat = probe.status().chat;
    probe
        .command(send(&chat, "k1", "hello there"), Vec::new())
        .await
        .unwrap();
    let commands = commands_until(&bridge, |command| command["type"] == "fill_prompt").await;
    let fill = commands.last().unwrap();
    assert_eq!(
        (fill["text"].as_str(), fill["mode"].as_str()),
        (Some("hello there "), Some("replace"))
    );
    file_until(&input, |bytes| bytes.ends_with(b"\x1b\r")).await;

    run.say(
        &host.id,
        &[
            event(json!({"kind": "turn_start", "turn": "t1", "session": SESSION})),
            event(
                json!({"kind": "user", "text": "hello there", "origin": "composer", "images": 0}),
            ),
            event(json!({"kind": "text", "turn": "t1", "block": "b1", "text": "Hi!"})),
            event(json!({"kind": "turn_end", "turn": "t1", "reason": "end_turn", "detail": ""})),
        ],
    );
    viewer
        .until(&mut probe, |viewer| {
            viewer.has(|body| {
                matches!(body, ChatEventBody::ItemAdded { item }
                if matches!(item.body, ItemBody::TurnEnd { .. }))
            })
        })
        .await;
    assert!(
        viewer.has(|body| matches!(body, ChatEventBody::ItemAdded { item }
        if matches!(&item.body, ItemBody::User { text, .. } if text == "hello there")))
    );
    let status = probe.status();
    assert_eq!(status.status.state, ConversationState::Idle);
    assert!(status.is_unseen);
    probe.seen().await;
    assert!(!probe.status().is_unseen);

    // `claude` ends: the conversation ends, and the bridge is closed after it.
    std::fs::write(run.ctl_file("claude-1.exit"), "0").unwrap();
    viewer
        .until(&mut probe, |viewer| {
            viewer.has(|body| {
                matches!(
                    body,
                    ChatEventBody::Ended {
                        reason: ChatEndReason::Exited
                    }
                )
            })
        })
        .await;
    assert_eq!(probe.status().ended, Some(ChatEndReason::Exited));
    let kept = file_until(&probe.folder().join("conversation.json"), |bytes| {
        contains(bytes, br#""endedBy":"exited""#)
    })
    .await;
    let kept: Value = serde_json::from_slice(&kept).unwrap();
    assert_eq!(kept["chats"], json!([SESSION]));
    run.stop().await;
}

async fn claude_args(served: &Served, run: u32) -> Vec<String> {
    let args = file_until(
        &served.run.ctl_file(&format!("claude-{run}.args")),
        |bytes| !bytes.is_empty(),
    )
    .await;
    serde_json::from_slice(&args).unwrap()
}

/// What `conversation.json` keeps of how the conversation in `host` started, once it says
/// `wanted`.
async fn kept_launch(served: &Served, host: &str, wanted: &[u8]) -> Value {
    let file = served
        .run
        .daemon
        .paths
        .data_dir()
        .join("chats")
        .join(host)
        .join("conversation.json");
    let bytes = file_until(&file, |bytes| contains(bytes, wanted)).await;
    let kept: Value = serde_json::from_slice(&bytes).unwrap();
    kept["launch"].clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tab_starts_in_full_access_and_in_the_worktree_it_chose() {
    let served = Served::start().await;

    // Full access, confirmed, in a worktree the CLI names, from the base the person chose.
    let (first, started) = served
        .start_chat(json!({
            "mode": "bypass", "confirmDangerous": true,
            "worktreeStart": {"base": "head", "setsBase": true},
        }))
        .await;
    assert_eq!(
        claude_args(&served, 1).await,
        [
            "--plugin-dir",
            "/fake/plugin",
            "--settings",
            r#"{"skipDangerousModePermissionPrompt":true,"worktree":{"baseRef":"head"},"env":{"CM_RENDEZVOUS":"/fake/s.json"}}"#,
            "--dangerously-skip-permissions",
            "--session-id",
            started.chat.session.as_str(),
            "--worktree",
        ]
    );
    let launch = kept_launch(&served, &first, b"\"setsBase\":true").await;
    assert_eq!(launch["mode"], "bypass");
    assert_eq!(
        launch["worktree"],
        json!({"name": null, "base": "head", "setsBase": true, "isExisting": false}),
        "[繼續] starts it the same way until something was said in it"
    );

    // A worktree that is there already, by its name, from the session's own base.
    let (second, started) = served
        .start_chat(
            json!({"worktreeStart": {"name": "fix-1", "base": "fresh", "isExisting": true}}),
        )
        .await;
    assert_eq!(
        claude_args(&served, 2).await,
        [
            "--plugin-dir",
            "/fake/plugin",
            "--settings",
            r#"{"env":{"CM_RENDEZVOUS":"/fake/s.json"}}"#,
            "--session-id",
            started.chat.session.as_str(),
            "--worktree",
            "fix-1",
        ]
    );
    let launch = kept_launch(&served, &second, b"\"isExisting\":true").await;
    assert_eq!(
        launch["worktree"],
        json!({"name": "fix-1", "base": "fresh", "setsBase": false, "isExisting": true})
    );

    // Full access needs its confirmation; a worktree is named one way only.
    let third = served.run.host().await;
    for extra in [
        json!({"mode": "bypass"}),
        json!({"worktree": "fix-1", "worktreeStart": {"name": "fix-1"}}),
        json!({"worktreeStart": {"setsBase": true}}),
    ] {
        let refused = served.start_in(&third.id, extra.clone()).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidRequest, "{extra}");
    }
    assert!(
        !served.run.ctl_file("claude-3.args").exists(),
        "nothing started for them"
    );
    served.stop().await;
}
