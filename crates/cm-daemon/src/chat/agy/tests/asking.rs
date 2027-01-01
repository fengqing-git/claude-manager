//! What the app asks beside the conversation, whether a program runs or not, and the worktree it
//! works in.

use std::time::Duration;

use cm_chat::wire::{BridgeCommand, BridgeMessage};
use cm_proto::{ApiError, ErrorCode};
use pretty_assertions::assert_eq;
use serde_json::json;
use tokio::time::{sleep, timeout};

use super::rig::{Rig, new, patience};
use crate::chat::runners::{Answers, Question, WorktreeLaunch};

pub(super) fn files() -> Question {
    Box::new(|request_id| BridgeCommand::ListFiles {
        request_id,
        query: "read".to_owned(),
        root: None,
        limit: 5,
    })
}

/// What comes of a question, or that it is over without that.
pub(super) async fn answer(answers: &mut Answers) -> Option<BridgeMessage> {
    let comes = timeout(patience(), answers.recv()).await;
    comes.expect("a question of the app's was neither answered nor over")
}

fn release() -> Question {
    Box::new(|request_id| BridgeCommand::WorktreeRelease {
        request_id,
        path: "/Users/someone/app/.claude/worktrees/x".to_owned(),
        wait: true,
    })
}

#[tokio::test(start_paused = true)]
async fn its_keeper_answers_while_a_program_runs_and_a_relay_alone_while_none_does() {
    let rig = Rig::new();
    rig.accounts.have_limit(1);
    let talk = rig.talked().await;
    let mut answers = talk.runner.ask(files()).await.unwrap();
    assert!(matches!(
        answer(&mut answers).await,
        Some(BridgeMessage::Files { .. })
    ));
    assert_eq!(rig.linux.wants(), ["new"]);

    let other = rig.talked().await;
    let mut answers = talk.runner.ask(files()).await.unwrap();
    assert!(matches!(
        answer(&mut answers).await,
        Some(BridgeMessage::Files { .. })
    ));
    assert_eq!(rig.linux.wants(), ["new", "new", "ask"]);
    assert_eq!(rig.linux.running(), 1, "no program was started for that");
    // The relay is there already, and then makes way for a program.
    let mut answers = talk.runner.ask(files()).await.unwrap();
    assert!(matches!(
        answer(&mut answers).await,
        Some(BridgeMessage::Files { .. })
    ));
    assert_eq!(rig.linux.wants().len(), 3);
    talk.say("k2", "hello").await;
    talk.after(2).await;
    assert!(other.now().ended.is_none());
}

/// Its folder may be gone for the moment. Whoever asked hears so at once, nobody tries on and on,
/// and the conversation rests on.
#[tokio::test(start_paused = true)]
async fn a_question_that_reaches_nobody_is_over_and_the_conversation_is_not() {
    let rig = Rig::new();
    rig.accounts.have_limit(1);
    let talk = rig.talked().await;
    let _other = rig.talked().await;
    for code in [
        ErrorCode::FolderMissing,
        ErrorCode::FolderForbidden,
        ErrorCode::InstanceNotRunning,
        ErrorCode::Busy,
    ] {
        for _ in 0..3 {
            rig.opener.refuse_next(ApiError::new(code, "no way"));
        }
        let mut answers = talk.runner.ask(files()).await.unwrap();
        assert!(answer(&mut answers).await.is_none(), "{code:?}");
        sleep(Duration::from_secs(60)).await;
        assert_eq!(rig.opener.refusals_left(), 2, "{code:?} is tried once");
        assert!(talk.now().ended.is_none(), "{code:?}");
        rig.opener.forget_refusals();
    }
    let mut answers = talk.runner.ask(files()).await.unwrap();
    assert!(answer(&mut answers).await.is_some());
    talk.say("k2", "hello").await;
    talk.after(2).await;
}

/// The tab closes with that: its worktree goes once nothing runs in it.
#[tokio::test(start_paused = true)]
async fn what_is_asked_last_is_done_though_no_program_runs() {
    let rig = Rig::new();
    rig.accounts.have_limit(1);
    let talk = rig.talked().await;
    let _other = rig.talked().await;
    let mut answers = talk.runner.ask(release()).await.unwrap();
    assert!(answer(&mut answers).await.is_some());
    talk.runner.finished().await;
}

#[tokio::test(start_paused = true)]
async fn it_begins_in_the_worktree_it_was_given_and_goes_on_there() {
    let rig = Rig::new();
    let mut config = new();
    config.launch.worktree = Some(WorktreeLaunch::default());
    let talk = rig.start(config);
    talk.say("k1", "hello").await;
    talk.shows(|_| (rig.linux.prompts().len() == 1).then_some(()))
        .await;
    let cwd = rig.linux.asked("session/new")[0]["params"]["cwd"].clone();
    let folder = rig.linux.inits()[0]["cwd"].as_str().unwrap().to_owned();
    assert_eq!(cwd, json!(format!("{folder}/.claude/worktrees/quiet-fox")));
    assert_eq!(talk.now().worktree.as_deref(), Some("quiet-fox"));
    talk.has("end: Done").await;
    rig.linux.kill();
    sleep(Duration::from_secs(5)).await;
    talk.say("k2", "again").await;
    talk.has("agy: You said: again").await;
    let init = rig.linux.inits().last().unwrap().clone();
    assert_eq!((init["worksIn"].clone(), init.get("worktree")), (cwd, None));
}
