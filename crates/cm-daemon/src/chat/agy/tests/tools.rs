//! The app's tools in a conversation: they know it before its program starts, and what they say
//! reaches the engine.

use std::time::Duration;

use cm_chat::conversation::PersonMessages;
use cm_proto::ErrorCode;
use cm_proto::chat::{ChatAction, PermissionModeId};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::rig::{Rig, STAND_IN, comes_to, new};
use crate::chat::persist::SavedConversation;
use crate::chat::runners::{OwnServer, OwnedLaunch, RunnerConfig};
use crate::mcp::agy::opening::Given;
use crate::mcp::session::is_tools_late;

fn crews() -> RunnerConfig {
    RunnerConfig {
        owned: Some(OwnedLaunch {
            server: OwnServer::Member("builtin:task/1/2".to_owned()),
            instructions: String::new(),
            env: Vec::new(),
            person: PersonMessages::AfterTurn,
            ready_within: Duration::ZERO,
            fallback_mode: None,
        }),
        ..new()
    }
}

#[tokio::test(start_paused = true)]
async fn they_know_it_before_its_program_starts_and_by_the_name_agy_gives_it() {
    let rig = Rig::new();
    let talk = rig.talked().await;
    let session = talk.now().chat.session;
    let begun = [
        format!("{STAND_IN} begins, a person's"),
        format!("{STAND_IN} is {session}"),
    ];
    assert_eq!(rig.tools.heard(), begun);
    // Another program of the same conversation has servers of its own.
    talk.say("k2", "crash").await;
    comes_to(|| rig.tools.heard().len() == 3).await;
    assert_eq!(
        rig.tools.heard()[2],
        format!("{session} begins, a person's")
    );
}

#[tokio::test(start_paused = true)]
async fn what_its_folder_brings_goes_to_the_program() {
    let rig = Rig::new();
    let notes = json!({ "name": "notes", "command": "agy-mcp", "args": ["user:notes"], "env": [] });
    rig.tools.give(Given {
        servers: vec![notes.clone()],
        ..Given::default()
    });
    let talk = rig.talked().await;
    let given = &rig.linux.asked("session/new")[0]["params"]["mcpServers"];
    assert_eq!(*given, json!([notes]));
    assert!(!talk.runner.desktop().await.unwrap().lacks_tools);
}

#[tokio::test(start_paused = true)]
async fn one_without_the_plugin_says_so() {
    let rig = Rig::new();
    rig.tools.give(Given {
        is_plugin_off: true,
        ..Given::default()
    });
    let talk = rig.talked().await;
    let words = talk.after(1).await;
    let said = words
        .iter()
        .filter(|word| *word == "notice: agy_plugin_off");
    assert_eq!(said.count(), 1, "{words:?}");
}

/// Opened again it is to plan still: a start with the plugin on does.
#[tokio::test(start_paused = true)]
async fn one_that_is_to_plan_is_kept_as_that_without_the_plugin() {
    let rig = Rig::new();
    rig.tools.give(Given {
        is_plugin_off: true,
        ..Given::default()
    });
    let mut config = new();
    config.launch.mode = Some(PermissionModeId::Plan);
    let talk = rig.start(config);
    talk.say("k1", "plan it").await;
    talk.has("notice: agy_plugin_off").await;
    let shown = talk.snapshot().await.controls.mode;
    assert_eq!(shown, Some(PermissionModeId::Default));
    assert_eq!(talk.now().running.mode, Some(PermissionModeId::Default));
    let is_kept = |saved: &SavedConversation| saved.queue.iter().any(|waiting| waiting.is_held);
    let last = talk.saved(is_kept).await.last.expect("what it ran on");
    assert_eq!(last.mode, Some(PermissionModeId::Plan));
    // Taken up again without a restart it goes by what the one that ended says.
    talk.host().end_for_desktop();
    let ended = talk.until(|status| status.ended.is_some()).await;
    assert_eq!(ended.running.mode, Some(PermissionModeId::Plan));
}

/// The person sends all the same, in the mode that is shown. A sub-session it starts then is to
/// have that one: in plan mode its first message would wait for somebody to come.
#[tokio::test(start_paused = true)]
async fn what_it_runs_on_is_not_what_it_is_kept_with_once_the_person_goes_on() {
    let rig = Rig::new();
    rig.tools.give(Given {
        is_plugin_off: true,
        ..Given::default()
    });
    let mut config = new();
    config.launch.mode = Some(PermissionModeId::Plan);
    let talk = rig.start(config);
    talk.say("k1", "plan it").await;
    talk.has("notice: agy_plugin_off").await;
    talk.act("k2", ChatAction::Retry, Vec::new()).await.unwrap();
    talk.has("agy: You said: plan it").await;
    assert_eq!(talk.now().running.mode, Some(PermissionModeId::Default));
    let is_done = |saved: &SavedConversation| saved.resume.is_some() && saved.queue.is_empty();
    let last = talk.saved(is_done).await.last.expect("what it ran on");
    assert_eq!(last.mode, Some(PermissionModeId::Plan), "the next start");
}

#[tokio::test(start_paused = true)]
async fn a_persons_opens_without_them_and_says_so() {
    let rig = Rig::new();
    rig.tools.are_late();
    let talk = rig.talked().await;
    assert!(talk.runner.desktop().await.unwrap().lacks_tools);
}

/// It can do nothing without them.
#[tokio::test(start_paused = true)]
async fn one_of_the_crews_is_not_opened_without_them() {
    let rig = Rig::new();
    let talk = rig.start(crews());
    talk.is_open().await;
    assert_eq!(
        rig.tools.heard()[0],
        format!("{STAND_IN} begins, the crew's")
    );

    let rig = Rig::new();
    rig.tools.are_late();
    let talk = rig.start(crews());
    let status = talk.until(|status| status.ended.is_some()).await;
    assert_eq!(status.refused, Some(ErrorCode::Busy));
    let failure = talk.host().bridge_failure();
    assert!(failure.as_ref().is_some_and(is_tools_late), "{failure:?}");
    assert_eq!(rig.linux.given(), [Value::Null; 0]);
}

/// Its program ended under it, and by now they do not get ready.
#[tokio::test(start_paused = true)]
async fn one_of_the_crews_is_not_opened_again_without_them_either() {
    let rig = Rig::new();
    let talk = rig.start(crews());
    talk.say("k1", "hello").await;
    talk.after(1).await;
    rig.tools.are_late();
    talk.say("k2", "crash").await;
    let status = talk.until(|status| status.ended.is_some()).await;
    assert_eq!(status.refused, Some(ErrorCode::Busy));
    let failure = talk.host().bridge_failure();
    assert!(failure.as_ref().is_some_and(is_tools_late), "{failure:?}");
}
