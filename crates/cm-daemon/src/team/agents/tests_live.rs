//! What agents on this computer show while they work, and messages to the ones that cannot
//! read them mid-run, with fake agent programs (see `tests.rs`).
#![cfg(unix)]

use base64::Engine;
use cm_proto::{
    AddTeamImage, HostAgentKind, SteerTeamJob, TeamDeliveryState, TeamJobItem, TeamOutputStream,
    TeamSteerWhen, TeamTranscriptQuery,
};

use super::tests::{CODEX_DONE, delegate, fake, recorded, register};
use crate::team::tests::fixture;

async fn items(fixture: &crate::team::tests::Fixture, job: &str) -> Vec<TeamJobItem> {
    fixture
        .team
        .transcript(TeamTranscriptQuery {
            job: job.to_owned(),
            after: None,
            before: None,
            limit: None,
        })
        .await
        .unwrap()
        .events
        .into_iter()
        .map(|event| event.item)
        .collect()
}

#[tokio::test]
async fn a_plain_program_shows_its_output_as_lines_with_its_errors() {
    let fixture = fixture().await;
    let control = fixture.root.join("tool");
    let body = r###"printf '\033[32mbuilding\033[0m\nstep 2\n\033]8;;https://x.test/?k=secret\007link\033]8;;\007\n'
echo 'warning: slow disk' >&2
printf 'done'"###;
    let program = fake(&control, "tool", body);
    register(
        &fixture,
        "Tool",
        HostAgentKind::Custom,
        &program,
        Vec::new(),
    )
    .await;
    let job = delegate(&fixture, "Tool", "Build it").await;
    let snapshot = fixture.waited(&job).await;
    assert_eq!(snapshot["state"], "review", "{snapshot}");
    let items = items(&fixture, &job).await;
    let stdout: String = items
        .iter()
        .filter_map(|item| match item {
            TeamJobItem::Output {
                stream: TeamOutputStream::Stdout,
                text,
            } => Some(text.clone()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(stdout, "\u{1b}[32mbuilding\u{1b}[0m\nstep 2\nlink\ndone");
    assert!(items.iter().any(|item| matches!(item,
        TeamJobItem::Output { stream: TeamOutputStream::Stderr, text } if text == "warning: slow disk")));
    assert!(matches!(&items[0], TeamJobItem::Message { text, .. } if text == "Build it"));
    let input = fixture
        .team
        .transcript(TeamTranscriptQuery {
            job: job.clone(),
            after: None,
            before: None,
            limit: None,
        })
        .await
        .unwrap()
        .input;
    assert!(!input.is_live && input.can_continue);
}

#[tokio::test]
async fn codex_events_read_like_claude_code_s() {
    let fixture = fixture().await;
    let control = fixture.root.join("codex");
    let program = fake(&control, "codex", CODEX_DONE);
    register(
        &fixture,
        "Codex",
        HostAgentKind::Codex,
        &program,
        Vec::new(),
    )
    .await;
    let job = delegate(&fixture, "Codex", "Fix the login test").await;
    assert_eq!(fixture.waited(&job).await["state"], "review");
    let items = items(&fixture, &job).await;
    assert!(items.iter().any(|item| matches!(item,
        TeamJobItem::Tool { name, input, .. } if name == "Bash" && input["command"] == "cargo test")));
    assert!(items.iter().any(|item| matches!(
        item,
        TeamJobItem::ToolResult {
            is_error: false,
            ..
        }
    )));
    assert!(
        matches!(items.last(), Some(TeamJobItem::Finished { text, .. }) if text.starts_with("## What I did"))
    );
}

#[tokio::test]
async fn a_message_to_a_working_codex_goes_with_its_images_when_the_run_ends() {
    let fixture = fixture().await;
    let control = fixture.root.join("codex");
    let body = r###"case "$*" in
*resume*) printf '%s\n' '{"type":"item.completed","item":{"id":"m","type":"agent_message","text":"with the screenshot"}}' '{"type":"turn.completed"}'; exit 0;;
esac
printf '%s\n' '{"type":"thread.started","thread_id":"01a1d6aa-a4c0-72a2-b06f-ce07465de3e5"}'
while [ ! -e "$CONTROL/go" ]; do sleep 0.02; done
printf '%s\n' '{"type":"item.completed","item":{"id":"m","type":"agent_message","text":"first"}}' '{"type":"turn.completed"}'"###;
    let program = fake(&control, "codex", body);
    register(
        &fixture,
        "Codex",
        HostAgentKind::Codex,
        &program,
        Vec::new(),
    )
    .await;
    let job = delegate(&fixture, "Codex", "Fix it").await;
    fixture.until(&job, |job| job.session.is_some()).await;
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        4,
        4,
        image::Rgba([1, 2, 3, 255]),
    ))
    .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
    .unwrap();
    let added = fixture
        .team
        .add_image(AddTeamImage {
            job: job.clone(),
            data: base64::engine::general_purpose::STANDARD.encode(&png),
        })
        .await
        .unwrap();
    let steered = fixture
        .team
        .steer(SteerTeamJob {
            job: job.clone(),
            message: "Match this screenshot".into(),
            images: vec![added.id],
            when: TeamSteerWhen::Now,
        })
        .await
        .unwrap();
    assert_eq!(steered.state, TeamDeliveryState::Queued);
    std::fs::write(control.join("go"), "").unwrap();
    fixture
        .until(&job, |job| {
            job.summary.as_deref() == Some("with the screenshot")
        })
        .await;
    let args: Vec<String> = recorded(&control, "args", 2)
        .lines()
        .map(str::to_owned)
        .collect();
    let at = args
        .iter()
        .position(|arg| arg == "--image")
        .expect("an image");
    let image = std::path::PathBuf::from(&args[at + 1]);
    assert!(image.starts_with(fixture.team.job(&job).unwrap().worktree));
    assert!(image.exists());
    assert_eq!(
        std::fs::read_to_string(image.parent().unwrap().join(".gitignore")).unwrap(),
        "*\n"
    );
    assert_eq!(recorded(&control, "stdin", 2), "Match this screenshot");
    let delivered = items(&fixture, &job).await.into_iter().any(|item| {
        matches!(item,
        TeamJobItem::Delivery { id, state: TeamDeliveryState::Delivered, .. } if id == steered.id)
    });
    assert!(delivered);
}

#[tokio::test]
async fn a_message_codex_finished_before_reading_waits_and_does_not_wake_it() {
    let fixture = fixture().await;
    let control = fixture.root.join("codex");
    let body = r###"printf '%s\n' '{"type":"thread.started","thread_id":"01a1d6aa-a4c0-72a2-b06f-ce07465de3e5"}'
while [ ! -e "$CONTROL/go" ]; do sleep 0.02; done
printf '%s\n' '{"type":"item.completed","item":{"id":"m","type":"agent_message","text":"first"}}' '{"type":"turn.completed"}'"###;
    let program = fake(&control, "codex", body);
    register(
        &fixture,
        "Codex",
        HostAgentKind::Codex,
        &program,
        Vec::new(),
    )
    .await;
    let job = delegate(&fixture, "Codex", "Fix it").await;
    fixture.until(&job, |job| job.session.is_some()).await;
    let steered = fixture
        .team
        .steer(SteerTeamJob {
            job: job.clone(),
            message: "Also update the README".into(),
            images: Vec::new(),
            when: TeamSteerWhen::Now,
        })
        .await
        .unwrap();
    assert_eq!(steered.state, TeamDeliveryState::Queued);
    std::fs::write(control.join("go"), "").unwrap();
    fixture
        .until(&job, |job| job.state == cm_proto::TeamJobState::Review)
        .await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(
        fixture.team.job(&job).unwrap().state,
        cm_proto::TeamJobState::Review,
        "not woken for the message"
    );
    assert!(recorded(&control, "args", 2).is_empty(), "no second run");
    let held = items(&fixture, &job).await.into_iter().any(|item| {
        matches!(item,
        TeamJobItem::Delivery { id, state: TeamDeliveryState::Queued, reason: Some(_) } if id == steered.id)
    });
    assert!(held, "the transcript says it waits");
}
