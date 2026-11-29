//! Under load: many bridge lines at once are all read, in order; and 50 MiB of terminal output
//! is followed to its end, with the process's CPU time reported.

use std::time::{Duration, Instant};

use cm_daemon::testing::ProbeLaunch;
use cm_proto::chat::{ChatEventBody, PermissionModeId};
use serde_json::json;

use crate::support::{Run, SESSION, commands_until, event, file_until, hello, open};

const FLOOD_MIB: u32 = 50;

/// This process's CPU time so far, as `ps` reads it for our own pid.
fn cpu_time() -> Duration {
    let output = cm_platform::std_child_output(std::process::Command::new("/bin/ps").args([
        "-o",
        "time=",
        "-p",
        &std::process::id().to_string(),
    ]))
    .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    let mut seconds = 0.0;
    for part in text.trim().split(':') {
        seconds = seconds * 60.0 + part.parse::<f64>().unwrap();
    }
    Duration::from_secs_f64(seconds)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn many_lines_at_once_are_all_read_in_order() {
    let run = Run::start().await;
    let host = run.host().await;
    let mut probe = run
        .chat(&host.id, ProbeLaunch::Resume(SESSION.into()))
        .await;
    let mut viewer = open(&mut probe).await;
    file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
    run.say(&host.id, &[hello(SESSION)]);
    commands_until(&run.bridge(&host.id), |command| {
        command["type"] == "read_modes"
    })
    .await;

    // Lines the engine has no use for, more than memory keeps, then a turn.
    let mut lines: Vec<serde_json::Value> = (0..20_000)
        .map(|index| json!({"type": "files_failed", "requestId": format!("x-{index}")}))
        .collect();
    lines.push(event(
        json!({"kind": "turn_start", "turn": "t1", "session": SESSION}),
    ));
    lines.push(event(
        json!({"kind": "text", "turn": "t1", "block": "b1", "text": "after all"}),
    ));
    lines.push(event(
        json!({"kind": "turn_end", "turn": "t1", "reason": "end_turn", "detail": ""}),
    ));
    run.say(&host.id, &lines);
    viewer
        .until(&mut probe, |viewer| {
            viewer.has(|body| {
                matches!(body, ChatEventBody::ItemAdded { item }
                if matches!(item.body, cm_proto::chat::ItemBody::TurnEnd { .. }))
            })
        })
        .await;
    assert!(viewer.has(|body| matches!(body, ChatEventBody::ItemChanged { item }
        if matches!(&item.body, cm_proto::chat::ItemBody::Assistant { text, .. } if text == "after all"))));
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fifty_mib_of_output_is_followed_to_its_end() {
    let run = Run::start().await;
    let host = run.host().await;
    let mut probe = run
        .chat(&host.id, ProbeLaunch::Resume(SESSION.into()))
        .await;
    let mut viewer = open(&mut probe).await;
    file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
    run.say(&host.id, &[hello(SESSION)]);
    commands_until(&run.bridge(&host.id), |command| {
        command["type"] == "read_modes"
    })
    .await;

    let (cpu, wall) = (cpu_time(), Instant::now());
    run.screen(1, "1.flood", &FLOOD_MIB.to_string());
    let rule = "─".repeat(40);
    run.screen(
        1,
        "2-footer",
        &format!("\x1b[H\x1b[2J{rule}\r\n❯ \r\n{rule}\r\n  ⏸ plan mode on (shift+tab to cycle)"),
    );
    viewer
        .within(&mut probe, Duration::from_secs(600), |viewer| {
            viewer.has(|body| {
                matches!(body, ChatEventBody::ControlsChanged { controls }
                if controls.mode == Some(PermissionModeId::Plan))
            })
        })
        .await;
    let (cpu, wall) = (cpu_time() - cpu, wall.elapsed());
    println!(
        "{FLOOD_MIB} MiB of terminal output: {:.2} s CPU in the daemon's process, {:.2} s wall, {:.1} ms CPU per MiB",
        cpu.as_secs_f64(),
        wall.as_secs_f64(),
        cpu.as_secs_f64() * 1000.0 / f64::from(FLOOD_MIB)
    );
    run.stop().await;
}
