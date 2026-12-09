//! A conversation started in Code Mode is resumed with it on, whatever account resumes it, and one
//! started without goes on without; where Claude Code refuses, it is tried once the other way, and
//! what the goal says then are Claude Code's own words.

use crate::support::{
    Crew, GOAL, LIMIT, Setup, answered, entered, failed_end, hello, settle, took,
};
use cm_daemon::testing::ScriptedConversation;
use cm_model::InstanceId;
use cm_proto::{CrewGoalState, CrewGoalWaitReason, InstancePatch, UpdateInstance, method};

const VARIABLE: &str = "CLAUDE_CODE_EXPERIMENTAL_CODE_MODE";
const OFF: &str = "This session was started in Code Mode (experimental), which is off, so it can't \
    be resumed.\nTo resume it, run:\nCLAUDE_CODE_EXPERIMENTAL_CODE_MODE=1 claude --resume 1";

async fn option(crew: &Crew, account: InstanceId, is_on: bool) {
    let options = if is_on {
        vec!["code-mode".to_owned()]
    } else {
        Vec::new()
    };
    crew.cli
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: account,
            patch: InstancePatch {
                claude_options: Some(options),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();
}

/// What its `claude` got for Code Mode besides the account's own option.
fn variable(conversation: &ScriptedConversation) -> Option<String> {
    let env = conversation.started_with()["env"].clone();
    let env: Vec<(String, String)> = serde_json::from_value(env).unwrap();
    env.into_iter()
        .find(|(name, _)| name == VARIABLE)
        .map(|(_, value)| value)
}

async fn now(crew: &Crew) -> ScriptedConversation {
    let goal = crew
        .until(GOAL, "on a lead", |goal| goal.chat.is_some())
        .await;
    crew.conversation(goal.chat.as_ref().unwrap()).await
}

/// Work's turn runs into a limit, and Personal resumes its conversation.
async fn handed_over(crew: &Crew) -> ScriptedConversation {
    let (goal, work) = crew.mid_turn(GOAL).await;
    crew.record(goal.session.as_deref().unwrap());
    work.line(failed_end("t1", LIMIT));
    let moved = crew.until_on(GOAL, crew.personal).await;
    let personal = crew.conversation(moved.chat.as_ref().unwrap()).await;
    assert_eq!(personal.started_with()["isResumed"], true);
    personal
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_in_code_mode_goes_on_in_it_on_an_account_without() {
    let crew = Crew::start(Setup::default()).await;
    option(&crew, crew.work, true).await;
    let personal = handed_over(&crew).await;
    assert_eq!(variable(&personal).as_deref(), Some("1"));
    personal.lines(hello());
    entered(&personal, "[Pilot handed over from").await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_without_goes_on_without_on_an_account_with_code_mode() {
    let crew = Crew::start(Setup::default()).await;
    option(&crew, crew.personal, true).await;
    let personal = handed_over(&crew).await;
    assert_eq!(variable(&personal).as_deref(), Some("0"));
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_account_after_its_option_changed_resumes_as_it_was_started() {
    let crew = Crew::start(Setup::default()).await;
    option(&crew, crew.work, true).await;
    let (_, work) = crew.answered(GOAL).await;
    assert_eq!(variable(&work), None, "the account's own option");
    crew.until_idle(GOAL).await;
    option(&crew, crew.work, false).await;
    let crew = crew.restarted().await;
    crew.leads.open(GOAL).await.unwrap();
    let again = now(&crew).await;
    assert_eq!(variable(&again).as_deref(), Some("1"), "over a restart too");
    crew.stop().await;
}

/// A goal of an earlier version: what it was started with was not kept.
async fn unknown(crew: &Crew) -> ScriptedConversation {
    let session = "3eaf9c51-b04d-4f6e-8182-4d5e6f708192";
    // Its Linux runs: a program that ends with it is no refusal.
    crew.boot(crew.work).await;
    crew.add_goal(GOAL);
    crew.core.edit_goal(GOAL, |goal| {
        goal.state = CrewGoalState::Idle;
        goal.session = Some(session.into());
        goal.lead = Some(crew.work);
    });
    crew.record(session);
    crew.leads.open(GOAL).await.unwrap();
    let work = now(crew).await;
    assert_eq!(variable(&work), None);
    work
}

/// The conversation after `before`, on the same session.
async fn after(crew: &Crew, before: &ScriptedConversation) -> ScriptedConversation {
    crate::common::eventually(|| async { before.is_closed() }).await;
    settle().await;
    let again = now(crew).await;
    assert!(!again.is_closed());
    again
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_is_tried_once_the_other_way_and_what_worked_is_kept() {
    let crew = Crew::start(Setup::default()).await;
    let work = unknown(&crew).await;
    work.claude_refused(OFF);
    let again = after(&crew, &work).await;
    assert_eq!(variable(&again).as_deref(), Some("1"));
    again.lines(hello());
    let goal = crew.until_running(GOAL).await;
    assert_eq!(goal.lead, Some(crew.work), "the same lead");
    crew.until_idle(GOAL).await;
    crew.leads.open(GOAL).await.unwrap();
    assert_eq!(variable(&now(&crew).await).as_deref(), Some("1"));
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn refused_either_way_the_goal_says_claude_codes_own_words() {
    let crew = Crew::start(Setup {
        has_personal: false,
        ..Setup::default()
    })
    .await;
    let work = unknown(&crew).await;
    work.claude_refused(OFF);
    let again = after(&crew, &work).await;
    // With it on, Claude Code asks the person first.
    again.asks_code_mode();
    let waiting = crew.until_waiting(GOAL).await.waiting.unwrap();
    assert_eq!(waiting.reason, CrewGoalWaitReason::Unavailable);
    assert_eq!(waiting.why, None, "Claude Code's own words");
    let words = waiting.detail.unwrap();
    assert!(
        words.starts_with("This session was started in Code Mode"),
        "{words}"
    );
    assert!(crew.core.observed().is_empty(), "no limit");
    // The person answered it, and opens the goal.
    crew.leads.open(GOAL).await.unwrap();
    let third = now(&crew).await;
    assert_eq!(variable(&third), None, "from the first way again");
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_goal_whose_account_never_agreed_to_code_mode_starts_without() {
    let crew = Crew::start(Setup::default()).await;
    option(&crew, crew.work, true).await;
    let goal = crew.start_goal(GOAL, "Fix the login page").await;
    let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
    work.asks_code_mode();
    let again = after(&crew, &work).await;
    assert_eq!(variable(&again).as_deref(), Some("0"));
    again.lines(hello());
    entered(&again, "Fix the login page").await;
    again.lines(took("t1", "Fix the login page"));
    again.lines(answered("t2", "Thanks", "Done."));
    assert_eq!(crew.until_running(GOAL).await.lead, Some(crew.work));
    crew.stop().await;
}
