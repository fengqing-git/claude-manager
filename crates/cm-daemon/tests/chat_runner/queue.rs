//! Messages that wait: `conversation.json` keeps them whole, a new runner takes them up as
//! [繼續] would, and an image goes to Linux before its message.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_daemon::testing::ProbeLaunch;
use cm_proto::chat::{
    ChatAction, ChatCommand, ChatCommandResult, ChatEventBody, ChatImage, ImageType, SendWhen,
};
use serde_json::{Value, json};

use crate::support::{
    Run, SESSION, commands_until, contains, event, file_until, hello, open, send,
};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01";

fn image() -> ChatImage {
    ChatImage {
        id: "img-1".into(),
        media_type: ImageType::Png,
        bytes: PNG.len() as u32,
        thumbnail: None,
    }
}

fn send_image(chat: &cm_proto::chat::ChatRef, key: &str, text: &str) -> ChatCommand {
    ChatCommand {
        chat: chat.clone(),
        key: key.into(),
        action: ChatAction::Send {
            text: text.into(),
            images: vec!["img-1".into()],
            when: SendWhen::Queue,
        },
        viewer: None,
    }
}

fn images_in(folder: &std::path::Path) -> usize {
    std::fs::read_dir(folder.join("images")).map_or(0, |entries| entries.count())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_queue_is_kept_whole_and_taken_up_again() {
    let run = Run::start().await;
    let first = run.host().await;
    let probe = run
        .chat(&first.id, ProbeLaunch::Resume(SESSION.into()))
        .await;
    let chat = probe.status().chat;
    let long = format!("first {}", "x".repeat(3000));
    // Before the plugin's `hello` the messages wait.
    assert_eq!(
        probe.command(send(&chat, "k1", &long), Vec::new()).await,
        Ok(ChatCommandResult::Queued { position: 1 })
    );
    assert_eq!(
        probe
            .command(
                send_image(&chat, "k2", "look"),
                vec![(image(), PNG.to_vec())]
            )
            .await,
        Ok(ChatCommandResult::Queued { position: 2 })
    );
    assert_eq!(
        images_in(probe.folder()),
        1,
        "the image waits in the host's folder"
    );
    let kept = file_until(&probe.folder().join("conversation.json"), |bytes| {
        contains(bytes, b"\"k2\"")
    })
    .await;
    let kept: Value = serde_json::from_slice(&kept).unwrap();
    assert_eq!(kept["chats"], json!([SESSION]));
    assert_eq!(
        kept["queue"][0]["text"], long,
        "whole, not the queue's preview"
    );
    assert_eq!(kept["queue"][1]["images"][0]["image"]["id"], "img-1");
    assert_eq!(kept["start"], json!({"kind": "resume", "session": SESSION}));
    file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
    probe.close().await;
    probe.finished().await;

    // [繼續]: what the first host kept starts the second.
    let second = run.host().await;
    let mut again = run
        .chat(&second.id, ProbeLaunch::Saved(first.id.clone()))
        .await;
    let mut viewer = open(&mut again).await;
    let args = file_until(&run.ctl_file("claude-2.args"), |bytes| !bytes.is_empty()).await;
    let args: Vec<String> = serde_json::from_slice(&args).unwrap();
    assert_eq!(args[args.len() - 2..], ["--resume", SESSION]);
    let is_back = |queue: &[cm_proto::chat::QueuedMessage]| {
        queue
            .iter()
            .map(|entry| entry.key.as_str())
            .eq(["k1", "k2"])
    };
    if !is_back(&viewer.snapshot.queue) {
        viewer
            .until(&mut again, |viewer| {
                viewer.has(
                    |body| matches!(body, ChatEventBody::QueueChanged { queue } if is_back(queue)),
                )
            })
            .await;
    }
    run.say(&second.id, &[hello(SESSION)]);
    let commands = commands_until(&run.bridge(&second.id), |command| {
        command["type"] == "fill_prompt"
    })
    .await;
    assert_eq!(commands.last().unwrap()["text"], format!("{long} "));
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_image_goes_to_linux_then_its_words_then_enter() {
    let run = Run::start().await;
    let host = run.host().await;
    let mut probe = run
        .chat(&host.id, ProbeLaunch::Resume(SESSION.into()))
        .await;
    let mut viewer = open(&mut probe).await;
    let bridge = run.bridge(&host.id);
    file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
    run.say(&host.id, &[hello(SESSION)]);
    commands_until(&bridge, |command| command["type"] == "read_modes").await;

    let chat = probe.status().chat;
    let sent = probe
        .command(
            send_image(&chat, "k1", "what is this"),
            vec![(image(), PNG.to_vec())],
        )
        .await;
    assert_eq!(sent, Ok(ChatCommandResult::Done));
    let commands = commands_until(&bridge, |command| command["type"] == "image").await;
    let saved = commands.last().unwrap();
    assert_eq!(
        (saved["id"].as_str(), saved["ext"].as_str()),
        (Some("img-1"), Some("png"))
    );
    assert_eq!(
        STANDARD.decode(saved["data"].as_str().unwrap()).unwrap(),
        PNG
    );
    let input = run.ctl_file("claude-1.input");
    file_until(&input, |bytes| {
        contains(bytes, b"\x1b[200~/fake/images/img-1.png\x1b[201~")
    })
    .await;
    let is_fill = |command: &Value| command["type"] == "fill_prompt" && command["over"].is_null();
    let commands = commands_until(&bridge, is_fill).await;
    let fill = commands.iter().find(|command| is_fill(command)).unwrap();
    assert_eq!(
        (fill["text"].as_str(), fill["mode"].as_str()),
        (Some(" what is this "), Some("append"))
    );
    file_until(&input, |bytes| bytes.ends_with(b"\r")).await;
    assert_eq!(
        images_in(probe.folder()),
        1,
        "kept until the CLI took the message"
    );

    run.say(
        &host.id,
        &[
            event(json!({"kind": "user", "text": "[Image #1] what is this", "origin": "composer", "images": 1})),
            event(json!({"kind": "turn_start", "turn": "t1", "session": SESSION})),
        ],
    );
    viewer
        .until(&mut probe, |viewer| {
            viewer.has(|body| matches!(body, ChatEventBody::ItemAdded { item }
                if matches!(&item.body, cm_proto::chat::ItemBody::User { images, .. } if images.len() == 1)))
        })
        .await;
    let deadline = tokio::time::Instant::now() + crate::support::WAIT;
    while images_in(probe.folder()) > 0 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the image was let go"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    run.stop().await;
}

/// A message's second image is asked for only once the first is in.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_images_of_a_message_that_waited_go_to_linux_all_the_same() {
    let run = Run::start().await;
    let host = run.host().await;
    let probe = run
        .chat(&host.id, ProbeLaunch::Resume(SESSION.into()))
        .await;
    let bridge = run.bridge(&host.id);
    file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
    let mut command = send_image(&probe.status().chat, "k1", "what are these");
    let ChatAction::Send { images, .. } = &mut command.action else {
        unreachable!()
    };
    images.push("img-2".into());
    let mut second = image();
    second.id = "img-2".into();
    let sent = probe
        .command(
            command,
            vec![(image(), PNG.to_vec()), (second, PNG.to_vec())],
        )
        .await;
    assert_eq!(sent, Ok(ChatCommandResult::Queued { position: 1 }));
    run.say(&host.id, &[hello(SESSION)]);
    for id in ["img-1", "img-2"] {
        let commands = commands_until(&bridge, |command| {
            command["type"] == "image" && command["id"] == id
        })
        .await;
        let saved = commands.last().unwrap();
        assert_eq!(
            STANDARD.decode(saved["data"].as_str().unwrap()).unwrap(),
            PNG,
            "{id}"
        );
    }
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unseen_end_is_kept_and_handed_back_to_the_engine() {
    let run = Run::start().await;
    let first = run.host().await;
    let mut probe = run
        .chat(&first.id, ProbeLaunch::Resume(SESSION.into()))
        .await;
    let mut viewer = open(&mut probe).await;
    file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
    run.say(&first.id, &[hello(SESSION)]);
    run.say(
        &first.id,
        &[
            event(json!({"kind": "turn_start", "turn": "t1", "session": SESSION})),
            event(json!({"kind": "turn_end", "turn": "t1", "reason": "end_turn", "detail": ""})),
        ],
    );
    viewer
        .until(&mut probe, |viewer| {
            viewer.has(|body| {
                matches!(body, ChatEventBody::ItemAdded { item }
                    if matches!(item.body, cm_proto::chat::ItemBody::TurnEnd { .. }))
            })
        })
        .await;
    assert!(probe.status().is_unseen);
    file_until(&probe.folder().join("conversation.json"), |bytes| {
        contains(bytes, br#""isUnseen":true"#)
    })
    .await;
    probe.close().await;
    probe.finished().await;

    // [繼續]: the engine has it again, until the person sees the conversation. Its status is
    // unseen from the first one on: never seen meanwhile, which would tell of an end anew.
    let second = run.host().await;
    let again = run
        .chat(&second.id, ProbeLaunch::Saved(first.id.clone()))
        .await;
    for _ in 0..50 {
        assert!(again.status().is_unseen, "shown seen before anyone saw it");
        tokio::time::sleep(std::time::Duration::from_millis(4)).await;
    }
    again.seen().await;
    assert!(!again.status().is_unseen);
    file_until(&again.folder().join("conversation.json"), |bytes| {
        contains(bytes, br#""isUnseen":false"#)
    })
    .await;
    run.stop().await;
}
