//! The transcript and messages from the user end to end: a scripted helper account's `claude`
//! runs, the events clients hear, the file on disk, and what reaches the helper's stdin.
#![cfg(unix)]

use std::time::Duration;

use base64::Engine;
use cm_proto::{
    AddTeamImage, Event, SteerTeamJob, TeamDeliveryState, TeamJobEvent, TeamJobItem, TeamJobState,
    TeamSpeaker, TeamSteerWhen, TeamTranscriptQuery,
};
use jiff::Timestamp;
use serde_json::{Value, json};
use tokio::sync::broadcast;

use crate::team::Team;
use crate::team::tests::{Fixture, SESSION, fixture, tool_use};

fn query(job: &str) -> TeamTranscriptQuery {
    TeamTranscriptQuery {
        job: job.to_owned(),
        after: None,
        before: None,
        limit: None,
    }
}

async fn transcript(team: &Team, job: &str) -> Vec<TeamJobEvent> {
    team.transcript(query(job)).await.unwrap().events
}

fn kind(item: &TeamJobItem) -> &'static str {
    match item {
        TeamJobItem::Started { .. } => "started",
        TeamJobItem::Message { .. } => "message",
        TeamJobItem::Delivery { .. } => "delivery",
        TeamJobItem::Text { .. } => "text",
        TeamJobItem::Thinking { .. } => "thinking",
        TeamJobItem::Tool { .. } => "tool",
        TeamJobItem::ToolResult { .. } => "toolResult",
        TeamJobItem::Todos { .. } => "todos",
        TeamJobItem::Output { .. } => "output",
        TeamJobItem::Notice { .. } => "notice",
        TeamJobItem::Finished { .. } => "finished",
    }
}

fn kinds(events: &[TeamJobEvent]) -> Vec<&'static str> {
    events.iter().map(|event| kind(&event.item)).collect()
}

/// The delivery states told for one message, in order.
fn deliveries(events: &[TeamJobEvent], message: &str) -> Vec<TeamDeliveryState> {
    events
        .iter()
        .filter_map(|event| match &event.item {
            TeamJobItem::Delivery { id, state, .. } if id == message => Some(*state),
            _ => None,
        })
        .collect()
}

/// Waits until the transcript says what `reached` looks for.
async fn until_told(team: &Team, job: &str, reached: impl Fn(&[TeamJobEvent]) -> bool) {
    for _ in 0..500 {
        if reached(&transcript(team, job).await) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!(
        "the transcript never got there: {:?}",
        transcript(team, job).await
    );
}

fn result(text: &str) -> Value {
    json!({"type": "result", "subtype": "success", "is_error": false, "result": text, "session_id": SESSION, "duration_ms": 1200})
}

fn replay(text: &str) -> Value {
    json!({"type": "user", "isReplay": true, "session_id": SESSION, "message": {"role": "user", "content": [{"type": "text", "text": text}]}})
}

fn steer(job: &str, message: &str, when: TeamSteerWhen) -> SteerTeamJob {
    SteerTeamJob {
        job: job.to_owned(),
        message: message.to_owned(),
        images: Vec::new(),
        when,
    }
}

/// Every `team.jobEvents` heard so far.
fn heard(events: &mut broadcast::Receiver<Event>) -> Vec<cm_proto::TeamJobEvents> {
    let mut heard = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let Event::TeamJobEvents(batch) = event {
            heard.push(*batch);
        }
    }
    heard
}

async fn finished(fixture: &mut Fixture) -> String {
    let (job, claude) = fixture.started(json!({})).await;
    claude
        .say(
            json!({"type": "assistant", "message": {"id": "msg_1", "content": [
                {"type": "thinking", "thinking": "The test reads the file twice."},
                {"type": "text", "text": "Fixing the reader."}
            ]}}),
        )
        .await;
    claude
        .say(tool_use(
            "toolu_1",
            "Edit",
            json!({"file_path": "/r/src/a.py", "old_string": "a", "new_string": "b"}),
        ))
        .await;
    claude
        .say(json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "toolu_1", "content": "ok"}]}}))
        .await;
    claude.say(result("## Done\nFixed the reader")).await;
    claude.exit(0).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;
    job
}

#[tokio::test]
async fn a_helper_s_work_is_recorded_numbered_written_and_told() {
    let mut fixture = fixture().await;
    let mut events = fixture.events.subscribe();
    let job = finished(&mut fixture).await;
    let recorded = transcript(&fixture.team, &job).await;
    assert_eq!(
        kinds(&recorded),
        [
            "message",
            "started",
            "thinking",
            "text",
            "tool",
            "toolResult",
            "finished"
        ]
    );
    let seqs: Vec<u64> = recorded.iter().map(|event| event.seq).collect();
    assert_eq!(seqs, (1..=7).collect::<Vec<_>>());
    assert!(
        matches!(&recorded[0].item, TeamJobItem::Message { from: TeamSpeaker::Leader, text, .. } if text == "Fix the login test")
    );
    // Clients heard the same events, in order, in batches that follow each other.
    let told: Vec<TeamJobEvent> = heard(&mut events)
        .into_iter()
        .filter(|batch| batch.job == job)
        .flat_map(|batch| batch.events)
        .collect();
    assert_eq!(told, recorded);
    let file = super::store::current(
        &crate::team::report::folder(&fixture.instances, fixture.main),
        &job,
    );
    assert_eq!(std::fs::read_to_string(file).unwrap().lines().count(), 7);
}

#[tokio::test]
async fn pages_follow_a_cursor_and_a_restarted_daemon_reads_them_back() {
    let mut fixture = fixture().await;
    let job = finished(&mut fixture).await;
    let after = fixture
        .team
        .transcript(TeamTranscriptQuery {
            after: Some(3),
            limit: Some(2),
            ..query(&job)
        })
        .await
        .unwrap();
    assert_eq!(
        after
            .events
            .iter()
            .map(|event| event.seq)
            .collect::<Vec<_>>(),
        [4, 5]
    );
    assert!(after.has_earlier && after.has_later);
    assert_eq!((after.next, after.first), (8, 1));
    let before = fixture
        .team
        .transcript(TeamTranscriptQuery {
            before: Some(3),
            ..query(&job)
        })
        .await
        .unwrap();
    assert_eq!(before.events.len(), 2);
    assert!(!before.has_earlier && before.has_later);

    let (linux, mut claudes) = crate::team::testing::FakeLinux::new();
    let restarted = Team::new(
        fixture.store.clone(),
        fixture.events.clone(),
        fixture.instances.clone(),
        linux,
        crate::team::testing::computer(&fixture.root),
        Box::new(|| cm_model::Language::En),
    );
    restarted.recover().await;
    let read_back = restarted.transcript(query(&job)).await.unwrap();
    assert_eq!(kinds(&read_back.events).len(), 7);
    assert_eq!(read_back.next, 8);
    assert!(read_back.input.can_continue && read_back.input.is_live);
    // Numbering goes on after what the file holds.
    restarted.reply(&job, "Also the docs".into()).await.unwrap();
    let mut claude = claudes.recv().await.unwrap();
    assert_eq!(claude.read_input().await, "Also the docs");
    until_told(&restarted, &job, |events| events.len() == 8).await;
    let events = transcript(&restarted, &job).await;
    assert_eq!(events[7].seq, 8);
    assert!(
        matches!(&events[7].item, TeamJobItem::Message { from: TeamSpeaker::Leader, text, .. } if text == "Also the docs")
    );
}

#[tokio::test]
async fn a_message_reaches_a_working_helper_and_input_closes_once_it_was_answered() {
    let mut fixture = fixture().await;
    let (job, mut claude) = fixture.started(json!({})).await;
    let steered = fixture
        .team
        .steer(steer(&job, "Also update the docs", TeamSteerWhen::Now))
        .await
        .unwrap();
    assert_eq!(steered.state, TeamDeliveryState::Queued);
    let written = claude.read_message().await.unwrap();
    assert_eq!(written["type"], "user");
    assert_eq!(
        written["message"]["content"][0]["text"],
        "Also update the docs"
    );
    until_told(&fixture.team, &job, |events| {
        deliveries(events, &steered.id) == [TeamDeliveryState::Queued, TeamDeliveryState::Sent]
    })
    .await;
    // Claude Code takes the first message, ends a turn without the second taken yet: input
    // stays open for it.
    claude.say(replay("Fix the login test")).await;
    claude.say(result("first turn")).await;
    claude.say(replay("Also update the docs")).await;
    until_told(&fixture.team, &job, |events| {
        deliveries(events, &steered.id).last() == Some(&TeamDeliveryState::Delivered)
    })
    .await;
    claude.say(result("## Done\nAnd the docs")).await;
    assert!(claude.input_ends().await, "input closes once nothing waits");
    claude.exit(0).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;
    let events = transcript(&fixture.team, &job).await;
    let message = events
        .iter()
        .position(|event| {
            matches!(
                &event.item,
                TeamJobItem::Message {
                    from: TeamSpeaker::User,
                    ..
                }
            )
        })
        .unwrap();
    assert!(
        matches!(&events[message].item, TeamJobItem::Message { id: Some(id), .. } if *id == steered.id)
    );
    let report = fixture.team.report(&job).await.unwrap();
    assert_eq!(
        report, "## Done\nAnd the docs",
        "the last turn's words are the report"
    );
}

#[tokio::test]
async fn a_message_to_a_gone_program_fails() {
    let mut fixture = fixture().await;
    let (job, mut claude) = fixture.started(json!({})).await;
    claude.input.close();
    let steered = fixture
        .team
        .steer(steer(&job, "Are you there?", TeamSteerWhen::Now))
        .await
        .unwrap();
    until_told(&fixture.team, &job, |events| {
        deliveries(events, &steered.id).last() == Some(&TeamDeliveryState::Failed)
    })
    .await;
    claude.exit(1).await;
}

#[tokio::test]
async fn a_message_the_helper_finished_before_reading_waits_for_the_next_reply() {
    let mut fixture = fixture().await;
    let (job, claude) = fixture.started(json!({})).await;
    let steered = fixture
        .team
        .steer(steer(
            &job,
            "Then add a changelog entry",
            TeamSteerWhen::AfterRun,
        ))
        .await
        .unwrap();
    claude.say(result("## Done")).await;
    claude.exit(0).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;
    // The finished task is not woken for it: no run starts, the leader hears it finished.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(fixture.claudes.try_recv().is_err(), "no run starts for it");
    assert_eq!(fixture.team.job(&job).unwrap().state, TeamJobState::Review);
    let events = transcript(&fixture.team, &job).await;
    assert_eq!(
        deliveries(&events, &steered.id),
        [TeamDeliveryState::Queued, TeamDeliveryState::Queued],
        "still waiting, now saying why"
    );
    assert!(events.iter().any(|event| matches!(&event.item,
        TeamJobItem::Delivery { id, state: TeamDeliveryState::Queued, reason: Some(reason) }
            if *id == steered.id && reason.contains("next reply"))));
    assert!(
        fixture
            .team
            .notifications()
            .await
            .iter()
            .any(|notification| notification.job == job),
        "its end is news for the main account"
    );
    // The next reply starts with it, and only then is it delivered.
    let replied = fixture
        .team
        .steer(steer(&job, "And bump the version", TeamSteerWhen::Now))
        .await
        .unwrap();
    let mut next = fixture.claudes.recv().await.unwrap();
    assert_eq!(next.option("--resume"), Some(SESSION));
    let input = next.read_input().await;
    assert!(input.starts_with("Then add a changelog entry"), "{input}");
    assert!(input.ends_with("And bump the version"), "{input}");
    next.say(replay(&input)).await;
    until_told(&fixture.team, &job, |events| {
        deliveries(events, &steered.id).last() == Some(&TeamDeliveryState::Delivered)
            && deliveries(events, &replied.id).last() == Some(&TeamDeliveryState::Delivered)
    })
    .await;
    next.say(result("## Done\nWith the changelog")).await;
    next.exit(0).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;
}

#[tokio::test]
async fn a_message_after_a_run_without_a_report_goes_on_with_it() {
    let mut fixture = fixture().await;
    let (job, claude) = fixture.started(json!({})).await;
    let steered = fixture
        .team
        .steer(steer(
            &job,
            "Then add a changelog entry",
            TeamSteerWhen::AfterRun,
        ))
        .await
        .unwrap();
    // The run ends without a report: the message is the next run.
    fixture.team.pause(&job).await.unwrap();
    assert!(claude_signal_or_exit(claude).await);
    let mut next = fixture.claudes.recv().await.unwrap();
    assert_eq!(next.option("--resume"), Some(SESSION));
    assert_eq!(next.read_input().await, "Then add a changelog entry");
    until_told(&fixture.team, &job, |events| {
        deliveries(events, &steered.id).last() == Some(&TeamDeliveryState::Sent)
    })
    .await;
    next.say(result("## Done")).await;
    next.exit(0).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;
}

/// A paused run's program: interrupted, it ends.
async fn claude_signal_or_exit(mut claude: crate::team::testing::FakeClaude) -> bool {
    let signal = claude.signal().await;
    claude.exit(130).await;
    signal.is_some()
}

#[tokio::test]
async fn messages_wait_when_the_helper_s_account_stops_and_never_start_it() {
    let mut fixture = fixture().await;
    let (job, mut claude) = fixture.started(json!({})).await;
    let steered = fixture
        .team
        .steer(steer(
            &job,
            "Then add a changelog entry",
            TeamSteerWhen::AfterRun,
        ))
        .await
        .unwrap();
    fixture.linux.stopped.lock().unwrap().push(fixture.helper);
    claude
        .ending
        .take()
        .unwrap()
        .send(cm_proto::NoticeCode::InstanceStopping)
        .unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    claude.exit(255).await;
    // Paused, or queued again to go on by itself once the account runs.
    let is_waiting =
        |job: &cm_proto::TeamJob| matches!(job.state, TeamJobState::Paused | TeamJobState::Queued);
    fixture.until(&job, is_waiting).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        fixture.claudes.try_recv().is_err(),
        "no run starts the stopped account"
    );
    assert!(is_waiting(&fixture.team.job(&job).unwrap()));
    assert_eq!(
        deliveries(&transcript(&fixture.team, &job).await, &steered.id),
        [TeamDeliveryState::Queued],
        "the message waits"
    );
    assert!(fixture.team.has_waiting_messages(&job));
}

#[tokio::test]
async fn interrupting_pauses_at_the_step_then_goes_on_with_the_message() {
    let mut fixture = fixture().await;
    let (job, mut claude) = fixture.started(json!({})).await;
    let steered = fixture
        .team
        .steer(steer(
            &job,
            "Stop, use the other API",
            TeamSteerWhen::Interrupt,
        ))
        .await
        .unwrap();
    assert_eq!(steered.job.state, TeamJobState::Pausing);
    assert_eq!(claude.signal().await, Some(cm_proto::Signal::Int));
    claude.exit(130).await;
    let mut next = fixture.claudes.recv().await.unwrap();
    assert_eq!(next.option("--resume"), Some(SESSION));
    assert_eq!(next.read_input().await, "Stop, use the other API");
    fixture
        .until(&job, |job| job.state == TeamJobState::Working)
        .await;
    next.say(result("## Done")).await;
    next.exit(0).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;
}

#[tokio::test]
async fn a_message_to_a_finished_task_continues_it() {
    let mut fixture = fixture().await;
    let job = finished(&mut fixture).await;
    let steered = fixture
        .team
        .steer(steer(&job, "Why b.py?", TeamSteerWhen::Now))
        .await
        .unwrap();
    assert_eq!(steered.job.state, TeamJobState::Working);
    let mut next = fixture.claudes.recv().await.unwrap();
    assert_eq!(next.read_input().await, "Why b.py?");
    // No acknowledgement: the turn that ends shows Claude Code read it anyway.
    next.say(result("Because")).await;
    until_told(&fixture.team, &job, |events| {
        deliveries(events, &steered.id).last() == Some(&TeamDeliveryState::Delivered)
    })
    .await;
    let events = transcript(&fixture.team, &job).await;
    let users = events
        .iter()
        .filter(|event| {
            matches!(
                &event.item,
                TeamJobItem::Message {
                    from: TeamSpeaker::User,
                    ..
                }
            )
        })
        .count();
    assert_eq!(users, 1, "recorded once, when it was sent");
    next.exit(0).await;
}

#[tokio::test]
async fn a_message_the_next_run_never_read_fails_rather_than_shows_delivered() {
    let mut fixture = fixture().await;
    let job = finished(&mut fixture).await;
    let steered = fixture
        .team
        .steer(steer(&job, "Why b.py?", TeamSteerWhen::Now))
        .await
        .unwrap();
    let mut next = fixture.claudes.recv().await.unwrap();
    assert_eq!(next.read_input().await, "Why b.py?");
    // Claude Code could not go on (signed out, conversation gone) and ended before taking it.
    next.exit(1).await;
    until_told(&fixture.team, &job, |events| {
        deliveries(events, &steered.id).last() == Some(&TeamDeliveryState::Failed)
    })
    .await;
    let states = deliveries(&transcript(&fixture.team, &job).await, &steered.id);
    assert!(
        !states.contains(&TeamDeliveryState::Delivered),
        "{states:?}"
    );
}

#[tokio::test]
async fn delivery_states_only_move_forward() {
    let mut fixture = fixture().await;
    let job = finished(&mut fixture).await;
    let team = &fixture.team;
    for state in [
        TeamDeliveryState::Queued,
        TeamDeliveryState::Delivered,
        TeamDeliveryState::Sent,
        TeamDeliveryState::Failed,
        TeamDeliveryState::Queued,
    ] {
        team.tell_delivery(&job, "m1", state, None);
    }
    team.tell_delivery(&job, "m2", TeamDeliveryState::Sent, None);
    team.tell_delivery(&job, "m2", TeamDeliveryState::Failed, None);
    team.flush_live(&job).await;
    let events = transcript(team, &job).await;
    assert_eq!(
        deliveries(&events, "m1"),
        [TeamDeliveryState::Queued, TeamDeliveryState::Delivered]
    );
    assert_eq!(
        deliveries(&events, "m2"),
        [TeamDeliveryState::Sent, TeamDeliveryState::Failed]
    );
}

#[tokio::test]
async fn images_travel_inside_the_message_and_their_thumbnails_stay() {
    let mut fixture = fixture().await;
    let (job, mut claude) = fixture.started(json!({})).await;
    let mut png = Vec::new();
    let picture = image::RgbaImage::from_pixel(8, 8, image::Rgba([200, 10, 10, 255]));
    image::DynamicImage::ImageRgba8(picture)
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
    assert!(added.image.thumbnail.is_some());
    let mut message = steer(&job, "", TeamSteerWhen::Now);
    message.images = vec![added.id.clone()];
    fixture.team.steer(message).await.unwrap();
    let written = claude.read_message().await.unwrap();
    let block = &written["message"]["content"][0];
    assert_eq!(block["type"], "image");
    assert_eq!(block["source"]["media_type"], "image/png");
    let data = block["source"]["data"].as_str().unwrap();
    assert!(
        image::load_from_memory(
            &base64::engine::general_purpose::STANDARD
                .decode(data)
                .unwrap()
        )
        .is_ok()
    );
    let events = transcript(&fixture.team, &job).await;
    assert!(
        events.iter().any(|event| matches!(&event.item,
        TeamJobItem::Message { images, .. } if images.len() == 1 && images[0].thumbnail.is_some()))
    );
    // An image goes with one message only.
    let mut again = steer(&job, "", TeamSteerWhen::Now);
    again.images = vec![added.id];
    assert!(fixture.team.steer(again).await.is_err());
    claude.exit(1).await;
}

#[tokio::test]
async fn a_refused_message_keeps_its_images() {
    let mut fixture = fixture().await;
    let (job, mut claude) = fixture.started(json!({})).await;
    fixture
        .team
        .cancel(&job, cm_proto::TeamSpeaker::User)
        .await
        .unwrap();
    assert_eq!(claude.signal().await, Some(cm_proto::Signal::Term));
    claude.exit(143).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Cancelled)
        .await;
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        4,
        4,
        image::Rgba([9, 9, 9, 255]),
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
    let mut message = steer(&job, "look", TeamSteerWhen::Now);
    message.images = vec![added.id.clone()];
    assert!(
        fixture.team.steer(message).await.is_err(),
        "a cancelled task takes none"
    );
    assert_eq!(
        fixture
            .team
            .live
            .held
            .take(&job, std::slice::from_ref(&added.id))
            .unwrap()
            .len(),
        1,
        "the image is still there to send"
    );
}

#[tokio::test]
async fn messages_are_refused_when_they_cannot_be_taken() {
    let mut fixture = fixture().await;
    let (job, mut claude) = fixture.started(json!({})).await;
    let empty = fixture
        .team
        .steer(steer(&job, "  ", TeamSteerWhen::Now))
        .await;
    assert!(empty.is_err());
    let mut too_many = steer(&job, "x", TeamSteerWhen::Now);
    too_many.images = (0..6).map(|n| format!("i{n}")).collect();
    assert!(fixture.team.steer(too_many).await.is_err());
    let unknown = fixture
        .team
        .steer(steer("t0000", "x", TeamSteerWhen::Now))
        .await;
    assert_eq!(unknown.unwrap_err().code, cm_proto::ErrorCode::NotFound);
    fixture
        .team
        .cancel(&job, cm_proto::TeamSpeaker::User)
        .await
        .unwrap();
    assert_eq!(claude.signal().await, Some(cm_proto::Signal::Term));
    claude.exit(143).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Cancelled)
        .await;
    let cancelled = fixture
        .team
        .steer(steer(&job, "go on", TeamSteerWhen::Now))
        .await;
    assert!(cancelled.unwrap_err().message.contains("cancelled"));
    assert!(
        !fixture
            .team
            .transcript(query(&job))
            .await
            .unwrap()
            .input
            .can_continue
    );
}

#[tokio::test]
async fn transcripts_go_with_pruned_tasks_and_deleted_accounts() {
    let mut fixture = fixture().await;
    let job = finished(&mut fixture).await;
    // Only accepted tasks count as finished for good.
    fixture
        .team
        .accept(&job, None, cm_proto::TeamSpeaker::Leader)
        .await
        .unwrap();
    let folder = crate::team::report::folder(&fixture.instances, fixture.main);
    let file = super::store::current(&folder, &job);
    assert!(file.exists());
    let stale = fixture
        .store
        .call(|store| store.list_team_jobs())
        .await
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    let mut newer = Vec::new();
    for n in 0..crate::team::limits::FINISHED_KEPT {
        let mut record = stale.clone();
        record.id = format!("tn{n:03}");
        // Newer for certain, even within the millisecond the task was accepted in.
        record.updated_at = Timestamp::now()
            .checked_add(jiff::SignedDuration::from_secs(1))
            .unwrap();
        newer.push(record);
    }
    fixture
        .store
        .call(move |store| {
            for record in &newer {
                store.save_team_job(record)?;
            }
            Ok(())
        })
        .await
        .unwrap();
    fixture.team.prune(fixture.main).await;
    assert!(fixture.team.job(&job).is_none());
    assert!(!file.exists(), "pruned with its task");

    let second = finished(&mut fixture).await;
    let file = super::store::current(&folder, &second);
    assert!(file.exists());
    fixture.team.forget_account(fixture.helper).await;
    assert!(!file.exists(), "removed with the account");
}
