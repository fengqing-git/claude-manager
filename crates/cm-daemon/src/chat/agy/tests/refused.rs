//! What keeps a conversation from beginning, as its host says it.

use std::time::Duration;

use cm_proto::{ApiError, ErrorCode};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use tokio::time::sleep;

use super::rig::{Rig, comes_to, config, new};
use crate::chat::runners::{LaunchStart, RunnerConfig};

async fn refused(rig: &Rig) -> ErrorCode {
    let talk = rig.start(new());
    let status = talk.until(|status| status.ended.is_some()).await;
    status.refused.expect("nobody hears why")
}

#[tokio::test(start_paused = true)]
async fn an_account_that_is_not_ready_says_why() {
    let rig = Rig::new();
    let why = ApiError::new(ErrorCode::ProviderSignedOut, "nobody is signed in");
    rig.accounts.are_unready(Some(why));
    assert_eq!(refused(&rig).await, ErrorCode::ProviderSignedOut);
    assert_eq!(rig.linux.wants(), [""; 0]);
}

#[tokio::test(start_paused = true)]
async fn what_its_keeper_says_is_said() {
    let failed = |reason: &str| json!({ "type": "failed", "reason": reason, "message": Value::Null, "said": Value::Null });
    let exited = |code: i64, said: &str| json!({ "type": "exited", "code": code, "said": said });
    let cases = [
        (failed("not_trusted"), ErrorCode::ProviderFolderNotTrusted),
        (failed("settings"), ErrorCode::ProviderSettingsBroken),
        (failed("worktree"), ErrorCode::WorktreeFailed),
        (failed("refused"), ErrorCode::ProviderFailed),
        (
            exited(127, "agy: not found"),
            ErrorCode::ProviderNotInstalled,
        ),
        (
            exited(78, "bad settings"),
            ErrorCode::ProviderSettingsBroken,
        ),
        (exited(1, "no such option"), ErrorCode::ProviderFailed),
    ];
    for (word, code) in cases {
        let rig = Rig::new();
        rig.linux.refuse_next(word.clone());
        assert_eq!(refused(&rig).await, code, "{word}");
        assert_eq!(
            rig.linux.given(),
            [Value::Null; 0],
            "nothing was asked of it"
        );
        super::rig::comes_to(|| rig.linux.running() == 0).await;
        sleep(Duration::from_secs(60)).await;
        // One more tells the keeper to go, where there is one.
        let has_keeper = word["reason"] != "not_trusted" && word["reason"] != "settings";
        assert_eq!(rig.opener.opened(), 1 + usize::from(has_keeper), "{word}");
    }
}

/// The keeper looks whether that was said before; it is told only of what the person said now.
#[tokio::test(start_paused = true)]
async fn its_keeper_hears_whether_the_person_trusts_the_folder() {
    for trusts_folder in [false, true] {
        let rig = Rig::new();
        let talk = rig.start(RunnerConfig {
            trusts_folder,
            ..new()
        });
        talk.is_open().await;
        let said = rig.linux.inits()[0].get("trustsFolder").cloned();
        assert_eq!(said, trusts_folder.then_some(json!(true)));
    }
}

/// Linux cannot see it, so this computer's name of it goes nowhere.
#[tokio::test(start_paused = true)]
async fn a_folder_linux_cannot_see_opens_nothing() {
    let rig = Rig::new();
    let talk = rig.start_at("\\\\server\\share", new());
    let status = talk.until(|status| status.ended.is_some()).await;
    assert_eq!(status.refused, Some(ErrorCode::FolderForbidden));
    assert_eq!(rig.linux.wants(), [""; 0]);
}

#[tokio::test(start_paused = true)]
async fn one_that_agy_lost_says_so() {
    let rig = Rig::new();
    let talk = rig.talked().await;
    let session = talk.now().chat.session;
    talk.runner.close().await;
    talk.runner.finished().await;
    rig.linux.forget();
    let again = rig.start(config(LaunchStart::Resume { session }));
    let status = again.until(|status| status.ended.is_some()).await;
    assert_eq!(status.refused, Some(ErrorCode::ProviderConversationMissing));
    super::rig::comes_to(|| rig.linux.running() == 0).await;
}

/// Two programs with the same conversation would write over each other's words.
#[tokio::test(start_paused = true)]
async fn one_that_is_open_in_a_terminal_is_not_opened_beside_it() {
    let rig = Rig::new();
    let talk = rig.talked().await;
    let session = talk.now().chat.session;
    talk.runner.close().await;
    talk.runner.finished().await;
    let programs = rig.linux.wants();
    rig.terminals.have(&[&session]);
    let resume = || {
        rig.start(config(LaunchStart::Resume {
            session: session.clone(),
        }))
    };
    let beside = resume();
    let status = beside.until(|status| status.ended.is_some()).await;
    assert_eq!(status.refused, Some(ErrorCode::ConversationInUse));
    assert_eq!(rig.linux.wants(), programs, "no program ran for it");
    rig.terminals.have(&[]);
    let after = resume();
    after.say("k2", "again").await;
    after.has("agy: You said: again").await;
}

/// A terminal takes a conversation up that has its program here. What is said there would be
/// written over what is said here, or the other way round.
#[tokio::test(start_paused = true)]
async fn one_that_a_terminal_took_up_meanwhile_gives_its_program_no_more() {
    let rig = Rig::new();
    let talk = rig.start(new());
    // It is told of also where something goes on in the background.
    talk.say("k1", "behind it").await;
    talk.has("agy: The server runs.").await;
    sleep(Duration::from_secs(30)).await;
    let session = talk.now().chat.session;
    rig.linux.have_in_terminal(&[&session]);
    rig.terminals.have(&[&session]);
    talk.say("k2", "hello").await;
    let status = talk.until(|status| status.ended.is_some()).await;
    assert_eq!(status.refused, Some(ErrorCode::ConversationInUse));
    assert_eq!(rig.linux.prompts(), ["behind it"]);
    let saved = talk.saved(|saved| !saved.queue.is_empty()).await;
    assert_eq!(saved.queue[0].text, "hello");
    comes_to(|| rig.linux.running() == 0).await;

    rig.linux.have_in_terminal(&[]);
    rig.terminals.have(&[]);
    let mut after = config(LaunchStart::Resume { session });
    after.queue = saved.queue;
    let after = rig.start(after);
    after.has("agy: You said: hello").await;
    assert_eq!(rig.linux.prompts(), ["behind it", "hello"]);
}

/// Nobody but its keepers sees the terminal.
#[tokio::test(start_paused = true)]
async fn one_whose_programs_find_a_terminal_in_it_time_and_again_stops() {
    let rig = Rig::new();
    let talk = rig.talked().await;
    let session = talk.now().chat.session;
    rig.linux.have_in_terminal(&[&session]);
    talk.say("k2", "again").await;
    let status = talk.until(|status| status.ended.is_some()).await;
    assert_eq!(status.refused, Some(ErrorCode::ConversationInUse));
    sleep(Duration::from_secs(600)).await;
    assert_eq!(rig.linux.wants(), ["new", "new", "end"]);
    assert_eq!(rig.linux.running(), 0);
    assert_eq!(rig.linux.prompts(), ["hello"]);
    let saved = talk.saved(|saved| !saved.queue.is_empty()).await;
    assert_eq!(saved.queue[0].text, "again");

    rig.linux.have_in_terminal(&[]);
    let mut after = config(LaunchStart::Resume { session });
    after.queue = saved.queue;
    let after = rig.start(after);
    after.has("agy: You said: again").await;
    assert_eq!(rig.linux.prompts(), ["hello", "again"]);
}

/// Nobody heard that a turn is to begin: its keeper looks only as it has the message.
#[tokio::test(start_paused = true)]
async fn what_was_said_while_no_way_was_there_is_not_written_over_a_terminals_words() {
    let rig = Rig::new();
    let talk = rig.talked().await;
    let session = talk.now().chat.session;
    let no_answer = ApiError::new(ErrorCode::GuestUnreachable, "no answer");
    rig.opener.refuse_next(no_answer);
    rig.linux.break_ways();
    talk.say("k2", "again").await;
    rig.linux.have_in_terminal(&[&session]);
    rig.terminals.have(&[&session]);
    let status = talk.until(|status| status.ended.is_some()).await;
    assert_eq!(status.refused, Some(ErrorCode::ConversationInUse));
    assert_eq!(rig.linux.prompts(), ["hello"]);
    assert_eq!(rig.linux.wants(), ["new", "join"]);
    let saved = talk.saved(|saved| !saved.queue.is_empty()).await;
    assert_eq!(saved.queue[0].text, "again");
}
