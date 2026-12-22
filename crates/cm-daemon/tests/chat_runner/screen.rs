//! The runner's screen watcher on Claude Code's own drawing: a switch of the mode walks the
//! footer key by key, before a resize and after it; and a window's resizes go once they stop
//! coming, and wait while the screen is read for something under way, at most a while.
//! (`[Image #N]` is read in `queue.rs`.)

use std::time::Duration;

use cm_client::HeldEvent;
use cm_daemon::testing::ProbeLaunch;
use cm_proto::TtySize;
use cm_proto::chat::{ChatAction, ChatCommand, ChatEventBody, ChatRef, PermissionModeId};
use serde_json::json;

use crate::support::{Run, SESSION, Viewer, commands_until, event, file_until, hello, open};

const SHIFT_TAB: &[u8] = b"\x1b[Z";

fn size(cols: u16) -> TtySize {
    TtySize { cols, rows: 30 }
}

fn set_mode(chat: &ChatRef, key: &str, mode: PermissionModeId) -> ChatCommand {
    ChatCommand {
        chat: chat.clone(),
        key: key.into(),
        action: ChatAction::SetMode {
            mode,
            confirm_dangerous: false,
        },
        viewer: None,
    }
}

fn presses(input: &[u8]) -> usize {
    input
        .windows(SHIFT_TAB.len())
        .filter(|window| *window == SHIFT_TAB)
        .count()
}

/// Waits for the mode switch to end in `mode`, as the controls say.
async fn switched_to(
    viewer: &mut Viewer,
    probe: &mut cm_daemon::testing::ChatProbe,
    mode: PermissionModeId,
) {
    viewer
        .until(probe, |viewer| {
            viewer
                .events
                .iter()
                .rev()
                .find_map(|event| match &event.body {
                    ChatEventBody::ControlsChanged { controls } => Some(controls),
                    _ => None,
                })
                .is_some_and(|controls| controls.mode == Some(mode) && controls.switching.is_none())
        })
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mode_switch_reads_the_footer_before_a_resize_and_after_it() {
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
    let input = run.ctl_file("claude-1.input");
    // The window shows the footer once the CLI drew it; the watcher reads it once quiet.
    let mut pane = run.terminal(&host.id).await;
    let mut shown = Vec::new();
    while !String::from_utf8_lossy(&shown).contains("? for shortcuts") {
        match tokio::time::timeout(crate::support::WAIT, pane.next_event()).await {
            Ok(Some(HeldEvent::Stdout(bytes))) => shown.extend_from_slice(&bytes),
            Ok(Some(_)) => {}
            other => panic!("the footer never showed: {other:?}"),
        }
    }
    tokio::time::sleep(Duration::from_millis(500)).await;

    // default → acceptEdits → plan: two presses, each read off the footer.
    let switched = probe
        .command(set_mode(&chat, "m1", PermissionModeId::Plan), Vec::new())
        .await;
    assert!(switched.is_ok(), "{switched:?}");
    switched_to(&mut viewer, &mut probe, PermissionModeId::Plan).await;
    let typed = file_until(&input, |bytes| presses(bytes) >= 2).await;
    assert_eq!(presses(&typed), 2);

    // The window resizes the terminal: the footer the CLI draws next is read all the same.
    pane.control().resize(90, 30).await.unwrap();
    run.until_size(&host.id, size(90)).await;
    let switched = probe
        .command(set_mode(&chat, "m2", PermissionModeId::Default), Vec::new())
        .await;
    assert!(switched.is_ok(), "{switched:?}");
    switched_to(&mut viewer, &mut probe, PermissionModeId::Default).await;
    let typed = file_until(&input, |bytes| presses(bytes) >= 4).await;
    assert_eq!(presses(&typed), 4, "plan → auto → default");
    drop(pane);
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn resizes_go_once_they_stop_coming() {
    let run = Run::start().await;
    let host = run.host().await;
    let probe = run
        .chat(&host.id, ProbeLaunch::Resume(SESSION.into()))
        .await;
    file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
    run.say(&host.id, &[hello(SESSION)]);
    commands_until(&run.bridge(&host.id), |command| {
        command["type"] == "read_modes"
    })
    .await;
    run.until_size(&host.id, size(100)).await;

    let pane = run.terminal(&host.id).await;
    let control = pane.control();
    for cols in [101, 102, 103, 104] {
        control.resize(cols, 30).await.unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    run.until_size(&host.id, size(104)).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    drop(pane);

    // The terminal's log, replayed to the next window, holds every size it took.
    let mut again = run.terminal(&host.id).await;
    let mut sizes = Vec::new();
    loop {
        let event = tokio::time::timeout(crate::support::WAIT, again.next_event())
            .await
            .unwrap()
            .unwrap();
        match event {
            HeldEvent::Resize(size) => sizes.push(size.cols),
            HeldEvent::Live { .. } => break,
            _ => {}
        }
    }
    assert_eq!(sizes, [100, 104], "only the last of a run of resizes goes");
    drop(again);
    assert_eq!(probe.status().ended, None);
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_resize_waits_while_the_screen_is_read_at_most_a_while() {
    let run = Run::start().await;
    let host = run.host().await;
    let mut probe = run.chat(&host.id, ProbeLaunch::New(SESSION.into())).await;
    let mut viewer = open(&mut probe).await;
    let bridge = run.bridge(&host.id);
    file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
    run.say(&host.id, &[hello(SESSION)]);
    commands_until(&bridge, |command| command["type"] == "read_modes").await;
    let pane = run.terminal(&host.id).await;
    let control = pane.control();
    // The screen is read for a confirmation until the CLI says the model changed.
    let switch = ChatCommand {
        chat: probe.status().chat,
        key: "m1".into(),
        action: ChatAction::SetModel {
            model: "sonnet".into(),
        },
        viewer: None,
    };
    probe.command(switch, Vec::new()).await.unwrap();
    let asked = commands_until(&bridge, |command| command["type"] == "switch_model").await;
    let request = asked.last().unwrap()["requestId"].clone();

    // Meanwhile a resize waits: not once quiet, but after the most it may.
    let asked = tokio::time::Instant::now();
    control.resize(110, 30).await.unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(run.size_of(&host.id).await, Some(size(100)), "held");
    run.until_size(&host.id, size(110)).await;
    assert!(
        asked.elapsed() >= Duration::from_millis(2_500),
        "not before the hold's end: {:?}",
        asked.elapsed()
    );

    // Once that is over, the one waiting goes at once.
    let asked = tokio::time::Instant::now();
    control.resize(120, 30).await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(run.size_of(&host.id).await, Some(size(110)), "held");
    let answer = json!({"kind": "model", "requestId": request, "model": "claude-sonnet-5-6",
        "text": "Set model to Sonnet 5.6"});
    run.say(&host.id, &[event(answer)]);
    run.until_size(&host.id, size(120)).await;
    assert!(
        asked.elapsed() < Duration::from_millis(2_800),
        "the switch let it go: {:?}",
        asked.elapsed()
    );
    viewer
        .until(&mut probe, |viewer| {
            viewer.has(|body| {
                matches!(body, ChatEventBody::ControlsChanged { controls }
                    if controls.picked_model.as_deref() == Some("sonnet"))
            })
        })
        .await;
    drop(pane);
    run.stop().await;
}
