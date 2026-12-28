//! A goal whose conversation has no record left goes on in a new conversation of the same lead by
//! itself, once, with all that waited, and its lead's account stays free for the other goals. A
//! record that is only not in place yet is waited for, what was said after a `/clear` goes on,
//! and what the person cleared stays cleared.

use std::io::Write;
use std::time::Duration;

use cm_daemon::testing::{
    Records, ScriptedConversation, answer_in_linux, break_linux, records_in_linux,
};
use cm_model::InstanceId;
use cm_proto::{
    CrewGoalState, CrewGoalWaitReason, CrewGoalWaitWhy, CrewGoalWaiting, InstanceState,
    InstanceTarget, StopInstance, TeamHandoverCause, method,
};
use serde_json::{Value, json};

use crate::common::{WAIT, eventually};
use crate::record::{changed_for, moved_on, path};
use crate::support::{
    Crew, GOAL, LIMIT, OTHER, Setup, WORK_CARD, attached, entered, event, failed_end, filled,
    hello, picture, settle, took, turn_end, until_closed, user,
};
use crate::waiting::{only_the_other_goes_on, stop_waiting};

const NEXT: &str = "5a6b7c8d-9e0f-4a1b-8c2d-3e4f5a6b7c8d";
const ELSEWHERE: &str = "3eaf9c51-b04d-4f6e-8182-4d5e6f708192";
const GONE: &str = "[Pilot conversation started again; the record of the earlier one is gone";
const CLEARED: &str = "[Pilot conversation started anew: the user cleared the earlier one]";

fn alone() -> Setup {
    Setup {
        has_personal: false,
        ..Setup::default()
    }
}

/// From now on `account`'s Linux says that its Claude Code finds its conversations there.
fn finds(crew: &Crew, account: InstanceId, records: Records) {
    records_in_linux(crew.daemon.paths.data_dir(), account, records).unwrap();
}

/// `account`'s Linux says that it has `bytes` of `session`.
fn has_there(crew: &Crew, account: InstanceId, session: &str, bytes: u64) {
    let said = format!("{{\"bytes\": {bytes}}}\n");
    let data = crew.daemon.paths.data_dir();
    answer_in_linux(data, account, &[session, "size"], &said).unwrap();
}

pub async fn stop(crew: &Crew, account: InstanceId) {
    let target = StopInstance {
        instance: account.to_string(),
        force: false,
    };
    crew.cli.call::<method::InstanceStop>(target).await.unwrap();
}

/// As [`stop`], while the goal is looked at over and over: it may stop in the middle of a look.
async fn stop_amid_looks(crew: &Crew, account: InstanceId) {
    let stopping = stop(crew, account);
    tokio::pin!(stopping);
    while tokio::time::timeout(Duration::from_millis(1), &mut stopping)
        .await
        .is_err()
    {
        crew.leads.recheck();
    }
}

pub async fn state_of(crew: &Crew, account: InstanceId) -> InstanceState {
    let target = InstanceTarget {
        instance: account.to_string(),
    };
    let found = crew.cli.call::<method::InstanceGet>(target).await.unwrap();
    found.status.state
}

async fn until_up(crew: &Crew, account: InstanceId) {
    let up = async {
        while state_of(crew, account).await != InstanceState::Running {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(WAIT, up).await.expect("it is started");
}

/// Work's Linux runs on this computer's conversations, one of the person's own among them.
async fn joined(setup: Setup) -> Crew {
    let crew = Crew::start(setup).await;
    crew.boot(crew.work).await;
    crew.record(ELSEWHERE);
    finds(&crew, crew.work, Records::Joined);
    crew
}

/// The goal's conversation ends with its account, and the goal is idle.
async fn idle(crew: &Crew, work: &ScriptedConversation) {
    work.account_stopping();
    crew.until_idle(GOAL).await;
    until_closed(work).await;
}

/// An idle goal that ran on Work; its session.
async fn ran(crew: &Crew) -> String {
    let (goal, work) = crew.answered(GOAL).await;
    idle(crew, &work).await;
    goal.session.unwrap()
}

/// The conversation that runs the goal now.
async fn now(crew: &Crew) -> ScriptedConversation {
    let goal = crew
        .until(GOAL, "in a conversation", |goal| {
            goal.chat
                .as_ref()
                .and_then(|chat| crew.runners.find(chat))
                .is_some_and(|found| !found.is_closed())
        })
        .await;
    crew.conversation(goal.chat.as_ref().unwrap()).await
}

/// `/clear`, as Claude Code tells it.
fn clear() -> Value {
    event(json!({ "kind": "command_output", "name": "clear", "args": "", "text": "" }))
}

/// A turn begins in another session, which the conversation is from then on.
fn turn_in(session: &str) -> Value {
    event(json!({ "kind": "turn_start", "turn": "t2", "session": session }))
}

async fn until_in(crew: &Crew, session: &str) {
    crew.until(GOAL, "in the other session", |goal| {
        goal.session.as_deref() == Some(session)
    })
    .await;
}

/// Claude Code was to take `session` up and finds no record of it.
async fn finds_none(work: &ScriptedConversation, session: &str) {
    assert_eq!(work.started_with()["isResumed"], true);
    assert_eq!(work.started_with()["session"], session);
    work.claude_refused(&format!("No conversation found with session ID: {session}"));
    until_closed(work).await;
}

pub async fn waits(crew: &Crew, why: CrewGoalWaitWhy) -> CrewGoalWaiting {
    let goal = crew
        .until(GOAL, "waiting for its record", |goal| {
            goal.waiting
                .as_ref()
                .is_some_and(|waiting| waiting.why == Some(why))
        })
        .await;
    assert!(goal.chat.is_none() && goal.host.is_none(), "{goal:?}");
    // It holds no seat, but for the moments it looks again.
    eventually(|| async { !crew.leads.leading(crew.work).contains(&GOAL.to_owned()) }).await;
    let waiting = goal.waiting.unwrap();
    assert_eq!(waiting.reason, CrewGoalWaitReason::ClaudeNotReady);
    waiting
}

/// Nothing more is started for the goal by itself.
async fn starts_nothing(crew: &Crew) {
    let started = crew.runners.count();
    crew.leads.recheck();
    settle().await;
    assert_eq!(crew.runners.count(), started);
}

/// The project's other goals go on with Work.
async fn work_is_free(crew: &Crew) {
    assert!(
        crew.core.observed().is_empty(),
        "{:?}",
        crew.core.observed()
    );
    let other = crew.start_goal(OTHER, "Write the release notes").await;
    assert_eq!(other.lead, Some(crew.work), "{other:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn one_known_to_be_gone_goes_on_in_a_new_conversation_at_once() {
    let crew = joined(Setup::default()).await;
    crew.core
        .set_page("Tasks at work:\n- t0001 “Login form” (Codex): working");
    let old = ran(&crew).await;
    let started = crew.runners.count();

    crew.leads.open(GOAL).await.unwrap();
    let (moved, next) = moved_on(&crew, &old).await;
    assert_eq!(
        crew.runners.count(),
        started + 1,
        "none is started to fail first"
    );
    changed_for(&moved, TeamHandoverCause::RecordMissing);
    assert_eq!(moved.lead, Some(crew.work));
    next.lines(hello());
    crew.until_running(GOAL).await;
    settle().await;
    assert!(
        filled(&next).is_empty(),
        "no turn was cut short: {:?}",
        filled(&next)
    );
    // The brief goes along with what the person says.
    crew.leads.say(GOAL, "k1", "How far is it?").await.unwrap();
    let brief = entered(&next, GONE).await;
    for words in [
        "could not come along]",
        "Fix the login page",
        "Tasks at work:",
    ] {
        assert!(brief.contains(words), "{words}: {brief}");
    }
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_claude_code_finds_none_of_takes_what_waits_along_and_leaves_its_account_free() {
    let crew = joined(Setup::default()).await;
    let old = ran(&crew).await;
    // Not known before Claude Code says so.
    finds(&crew, crew.work, Records::Unsaid);
    crew.leads
        .say_with(GOAL, "k1", "Like this", &[picture(1)])
        .await
        .unwrap();
    let work = now(&crew).await;
    finds(&crew, crew.work, Records::Joined);
    finds_none(&work, &old).await;

    let (moved, next) = moved_on(&crew, &old).await;
    changed_for(&moved, TeamHandoverCause::RecordMissing);
    assert_eq!(moved.lead, Some(crew.work));
    next.lines(hello());
    let brief = entered(&next, GONE).await;
    next.lines(took("t1", &brief));
    attached(&next, 0, 1).await;
    entered(&next, "Like this").await;
    settle().await;
    let times = filled(&next)
        .iter()
        .filter(|text| text.contains("Like this"))
        .count();
    assert_eq!(times, 1, "{:?}", filled(&next));
    assert_eq!(next.saved_images().len(), 1);
    work_is_free(&crew).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_cut_short_goes_on_in_the_new_conversation() {
    let crew = joined(Setup::default()).await;
    crew.boot(crew.personal).await;
    let (goal, work) = crew.answered(GOAL).await;
    let old = goal.session.unwrap();
    crew.record(&old);
    crew.leads.say(GOAL, "k1", "Make it green").await.unwrap();
    entered(&work, "Make it green").await;
    work.lines(took("t2", "Make it green"));
    settle().await;
    work.line(failed_end("t2", LIMIT));
    crew.until_on(GOAL, crew.personal).await;
    let personal = now(&crew).await;
    std::fs::remove_file(path(&crew, &old)).unwrap();
    finds(&crew, crew.personal, Records::Joined);
    finds_none(&personal, &old).await;

    let (moved, next) = moved_on(&crew, &old).await;
    changed_for(&moved, TeamHandoverCause::RecordMissing);
    assert_eq!(moved.lead, Some(crew.personal));
    next.lines(hello());
    // Nobody says anything: the turn goes on by itself, with what it was to answer.
    let brief = entered(&next, GONE).await;
    next.lines(took("t3", &brief));
    if !brief.contains("Make it green") {
        entered(&next, "Make it green").await;
    }
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_conversation_that_fails_too_is_tried_no_further() {
    let crew = joined(alone()).await;
    let old = ran(&crew).await;
    crew.leads.open(GOAL).await.unwrap();
    let (moved, next) = moved_on(&crew, &old).await;
    next.claude_refused("Something else is wrong.");
    let waiting = crew.until_waiting(GOAL).await.waiting.unwrap();
    assert_eq!(waiting.reason, CrewGoalWaitReason::Unavailable);
    starts_nothing(&crew).await;

    // Opened, it is that one again, not a third.
    crew.leads.open(GOAL).await.unwrap();
    let again = now(&crew).await;
    assert_eq!(again.started_with()["isResumed"], false);
    let goal = crew.goal(GOAL);
    assert_eq!(goal.session, moved.session);
    assert_eq!(goal.lead_changes.len(), 1);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_only_in_its_linux_is_taken_up_unless_claude_code_finds_none() {
    let crew = joined(Setup::default()).await;
    finds(&crew, crew.work, Records::Own);
    let old = ran(&crew).await;
    crew.leads.open(GOAL).await.unwrap();
    let work = now(&crew).await;
    assert_eq!(work.started_with()["isResumed"], true);
    work.lines(hello());
    let goal = crew.until_running(GOAL).await;
    assert_eq!(goal.session.as_deref(), Some(old.as_str()));
    assert!(goal.lead_changes.is_empty());

    idle(&crew, &work).await;
    crew.leads.open(GOAL).await.unwrap();
    let work = now(&crew).await;
    finds_none(&work, &old).await;
    let (moved, _) = moved_on(&crew, &old).await;
    changed_for(&moved, TeamHandoverCause::RecordMissing);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn conversations_not_in_its_linux_yet_are_waited_for() {
    goes_on_once_in_place(Records::Apart).await;
}

/// What is there may be only the beginning of the record.
#[tokio::test(flavor = "multi_thread")]
async fn conversations_still_being_moved_are_waited_for() {
    goes_on_once_in_place(Records::Moving).await;
}

async fn goes_on_once_in_place(records: Records) {
    let crew = joined(Setup::default()).await;
    let old = ran(&crew).await;
    crew.record(&old);
    finds(&crew, crew.work, records);
    let started = crew.runners.count();
    crew.leads.open(GOAL).await.unwrap();
    let waiting = waits(&crew, CrewGoalWaitWhy::RecordsNotMounted).await;
    assert_eq!(waiting.worker.unwrap().name, "Work");
    crew.leads.say(GOAL, "k1", "How far is it?").await.unwrap();
    starts_nothing(&crew).await;
    assert_eq!(crew.runners.count(), started, "none is started to fail");
    work_is_free(&crew).await;

    finds(&crew, crew.work, Records::Joined);
    crew.leads.recheck();
    let again = now(&crew).await;
    assert_eq!(again.started_with()["session"], old);
    assert_eq!(again.started_with()["isResumed"], true);
    again.lines(hello());
    entered(&again, "How far is it?").await;
    assert!(crew.goal(GOAL).lead_changes.is_empty());
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_goal_stopped_while_it_waits_for_them_waits_for_the_person() {
    let crew = joined(Setup::default()).await;
    let old = ran(&crew).await;
    crew.record(&old);
    let (goal, work) = crew.answered(OTHER).await;
    crew.record(goal.session.as_deref().unwrap());
    work.account_stopping();
    crew.until_idle(OTHER).await;
    finds(&crew, crew.work, Records::Apart);
    for goal in [GOAL, OTHER] {
        crew.leads.open(goal).await.unwrap();
        let waiting = crew.until_waiting(goal).await.waiting.unwrap();
        assert_eq!(waiting.why, Some(CrewGoalWaitWhy::RecordsNotMounted));
    }
    stop_waiting(&crew).await;

    finds(&crew, crew.work, Records::Joined);
    only_the_other_goes_on(&crew, crew.work).await;

    crew.leads.say(GOAL, "k1", "How far is it?").await.unwrap();
    let again = now(&crew).await;
    assert_eq!(again.started_with()["session"], old);
    again.lines(hello());
    entered(&again, "How far is it?").await;
    crew.stop().await;
}

/// Its Linux ran only after its record was looked for, and moves the conversations then.
#[tokio::test(flavor = "multi_thread")]
async fn a_start_kept_waiting_by_the_move_leaves_the_goal_to_wait() {
    is_left_to_wait(Records::Moving).await;
}

/// All that Linux has of it then is an old copy on its own disk, which nobody goes on from.
#[tokio::test(flavor = "multi_thread")]
async fn a_start_kept_waiting_by_the_mount_leaves_the_goal_to_wait() {
    is_left_to_wait(Records::Apart).await;
}

async fn is_left_to_wait(records: Records) {
    let crew = joined(Setup::default()).await;
    crew.leads.time_records(Duration::ZERO);
    let old = ran(&crew).await;
    crew.record(&old);
    crew.leads.open(GOAL).await.unwrap();
    let work = now(&crew).await;
    crew.leads.say(GOAL, "k1", "How far is it?").await.unwrap();
    finds(&crew, crew.work, records);
    until_closed(&work).await;
    waits(&crew, CrewGoalWaitWhy::RecordsNotMounted).await;
    starts_nothing(&crew).await;
    work_is_free(&crew).await;

    finds(&crew, crew.work, Records::Joined);
    crew.leads.recheck();
    let again = now(&crew).await;
    assert_eq!(again.started_with()["session"], old);
    assert_eq!(again.started_with()["isResumed"], true);
    again.lines(hello());
    entered(&again, "How far is it?").await;
    assert!(crew.goal(GOAL).lead_changes.is_empty());
    crew.stop().await;
}

/// This computer holds none of it: whether its Linux does is for Claude Code to say.
#[tokio::test(flavor = "multi_thread")]
async fn one_only_its_linux_may_have_is_not_left_to_wait() {
    let crew = joined(Setup::default()).await;
    crew.leads.time_records(Duration::ZERO);
    let old = ran(&crew).await;
    finds(&crew, crew.work, Records::Apart);
    crew.leads.open(GOAL).await.unwrap();
    let work = now(&crew).await;
    // A start is first looked at after five seconds.
    tokio::time::sleep(Duration::from_secs(8)).await;
    assert!(!work.is_closed());
    work.lines(hello());
    let goal = crew.until_running(GOAL).await;
    assert_eq!(goal.session.as_deref(), Some(old.as_str()));
    settle().await;
    let state = crew.goal(GOAL).state;
    assert_eq!(state, CrewGoalState::Running, "its start was no idle time");
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_not_found_before_all_are_in_place_is_no_reason_for_a_new_conversation() {
    let crew = joined(Setup::default()).await;
    let old = ran(&crew).await;
    finds(&crew, crew.work, Records::Apart);
    crew.leads.open(GOAL).await.unwrap();
    let work = now(&crew).await;
    finds_none(&work, &old).await;
    waits(&crew, CrewGoalWaitWhy::RecordsNotMounted).await;
    // The move to this computer ended without all of its own: nothing brings it by itself.
    finds(&crew, crew.work, Records::Joining);
    starts_nothing(&crew).await;
    waits(&crew, CrewGoalWaitWhy::RecordNotFound).await;

    crew.record(&old);
    finds(&crew, crew.work, Records::Joined);
    crew.leads.recheck();
    let again = now(&crew).await;
    assert_eq!(again.started_with()["session"], old);
    assert_eq!(again.started_with()["isResumed"], true);
    assert!(crew.goal(GOAL).lead_changes.is_empty());
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_stopped_meanwhile_is_not_started_again_for_it() {
    let crew = joined(Setup::default()).await;
    let old = ran(&crew).await;
    crew.record(&old);
    finds(&crew, crew.work, Records::Apart);
    crew.leads.open(GOAL).await.unwrap();
    waits(&crew, CrewGoalWaitWhy::RecordsNotMounted).await;
    stop_amid_looks(&crew, crew.work).await;
    starts_nothing(&crew).await;
    waits(&crew, CrewGoalWaitWhy::RecordsAccountStopped).await;
    // Unless the person opens the goal.
    crew.leads.open(GOAL).await.unwrap();
    assert_eq!(now(&crew).await.started_with()["session"], old);
    crew.stop().await;
}

/// As for any run of a goal: nobody stopped it.
#[tokio::test(flavor = "multi_thread")]
async fn an_account_that_broke_meanwhile_is_started_again() {
    let crew = joined(Setup::default()).await;
    let old = ran(&crew).await;
    crew.record(&old);
    finds(&crew, crew.work, Records::Apart);
    crew.leads.open(GOAL).await.unwrap();
    waits(&crew, CrewGoalWaitWhy::RecordsNotMounted).await;
    break_linux(crew.daemon.paths.data_dir(), crew.work).unwrap();
    let again = now(&crew).await;
    assert_eq!(again.started_with()["session"], old);
    assert_eq!(again.started_with()["isResumed"], true);
    crew.stop().await;
}

/// The move ended without it: it stays in its Linux, where its Claude Code looks for it.
#[tokio::test(flavor = "multi_thread")]
async fn one_the_move_left_behind_is_not_waited_for() {
    let crew = joined(Setup::default()).await;
    let old = ran(&crew).await;
    finds(&crew, crew.work, Records::Joining);
    crew.leads.open(GOAL).await.unwrap();
    let work = now(&crew).await;
    finds_none(&work, &old).await;
    waits(&crew, CrewGoalWaitWhy::RecordNotFound).await;
    starts_nothing(&crew).await;
    // Opened, it is tried again.
    crew.leads.open(GOAL).await.unwrap();
    assert_eq!(now(&crew).await.started_with()["session"], old);
    assert!(crew.goal(GOAL).lead_changes.is_empty());
    crew.stop().await;
}

/// Work reached its limit during a turn of the goal, whose record is on this computer; Personal,
/// which is next, does not find its conversations there yet. The goal's session.
async fn left_to_personal(crew: &Crew) -> String {
    crew.boot(crew.personal).await;
    finds(crew, crew.personal, Records::Apart);
    let (goal, work) = crew.mid_turn(GOAL).await;
    let old = goal.session.unwrap();
    crew.record(&old);
    work.line(failed_end("t1", LIMIT));
    let waiting = waits(crew, CrewGoalWaitWhy::RecordsNotMounted).await;
    assert_eq!(waiting.worker.unwrap().name, "Personal");
    old
}

#[tokio::test(flavor = "multi_thread")]
async fn the_next_lead_waits_for_its_conversations_too() {
    let crew = Crew::start(Setup::default()).await;
    let old = left_to_personal(&crew).await;
    finds(&crew, crew.personal, Records::Joined);
    crew.leads.recheck();
    let moved = crew.until_on(GOAL, crew.personal).await;
    assert_eq!(moved.session.as_deref(), Some(old.as_str()));
    let personal = now(&crew).await;
    assert_eq!(personal.started_with()["isResumed"], true);
    personal.lines(hello());
    entered(&personal, "[Pilot handed over from 駕駛員").await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_next_lead_stopped_meanwhile_is_not_started_again_for_it_either() {
    let crew = Crew::start(Setup::default()).await;
    let old = left_to_personal(&crew).await;
    stop_amid_looks(&crew, crew.personal).await;
    let waiting = waits(&crew, CrewGoalWaitWhy::RecordsAccountStopped).await;
    assert_eq!(waiting.worker.unwrap().name, "Personal");
    starts_nothing(&crew).await;
    waits(&crew, CrewGoalWaitWhy::RecordsAccountStopped).await;
    assert_eq!(state_of(&crew, crew.personal).await, InstanceState::Stopped);
    // Unless the person opens the goal.
    crew.leads.open(GOAL).await.unwrap();
    goes_on_with_personal(&crew, &old).await;
    crew.stop().await;
}

/// Work reached its limit during a turn of the goal, whose record is on this computer, and finds
/// its conversations as `records` says; Personal, whose are all in place, is next. The goal's
/// session.
async fn left_by_work(crew: &Crew, records: Records) -> String {
    crew.boot(crew.personal).await;
    finds(crew, crew.personal, Records::Joined);
    let (goal, work) = crew.mid_turn(GOAL).await;
    let old = goal.session.unwrap();
    crew.record(&old);
    finds(crew, crew.work, records);
    work.line(failed_end("t1", LIMIT));
    old
}

/// The goal waits for what Work still has.
async fn waits_for_work(crew: &Crew, why: CrewGoalWaitWhy) {
    let waiting = waits(crew, why).await;
    assert_eq!(waiting.worker.unwrap().name, "Work", "whose it waits for");
    starts_nothing(crew).await;
    waits(crew, why).await;
}

/// Personal goes on with `session`.
async fn goes_on_with_personal(crew: &Crew, session: &str) {
    let moved = crew.until_on(GOAL, crew.personal).await;
    assert_eq!(moved.session.as_deref(), Some(session));
    let personal = now(crew).await;
    assert_eq!(personal.started_with()["isResumed"], true);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_next_lead_waits_for_what_the_last_one_still_moves() {
    let crew = joined(Setup::default()).await;
    let old = left_by_work(&crew, Records::Moving).await;
    waits_for_work(&crew, CrewGoalWaitWhy::RecordsNotMounted).await;

    // Stopped in the middle of it, half of the record is all there is.
    stop(&crew, crew.work).await;
    waits_for_work(&crew, CrewGoalWaitWhy::RecordsAccountStopped).await;
    assert_eq!(state_of(&crew, crew.work).await, InstanceState::Stopped);

    finds(&crew, crew.work, Records::Joined);
    crew.boot(crew.work).await;
    crew.leads.recheck();
    goes_on_with_personal(&crew, &old).await;
    crew.stop().await;
}

/// Whether it stopped or broke; only the person has it started for this.
#[tokio::test(flavor = "multi_thread")]
async fn opened_again_the_goal_has_the_last_account_started_for_the_rest() {
    for breaks in [false, true] {
        let crew = joined(Setup::default()).await;
        let old = left_by_work(&crew, Records::Moving).await;
        waits_for_work(&crew, CrewGoalWaitWhy::RecordsNotMounted).await;
        if breaks {
            break_linux(crew.daemon.paths.data_dir(), crew.work).unwrap();
        } else {
            stop(&crew, crew.work).await;
        }
        waits_for_work(&crew, CrewGoalWaitWhy::RecordsAccountStopped).await;

        crew.leads.open(GOAL).await.unwrap();
        waits_for_work(&crew, CrewGoalWaitWhy::RecordsNotMounted).await;
        until_up(&crew, crew.work).await;
        finds(&crew, crew.work, Records::Joined);
        crew.leads.recheck();
        goes_on_with_personal(&crew, &old).await;
        crew.stop().await;
    }
}

/// It was to go on with the goal itself as it was seen to move it.
#[tokio::test(flavor = "multi_thread")]
async fn the_next_lead_waits_for_what_the_last_one_moved_for_its_own_turn() {
    let crew = joined(Setup::default()).await;
    crew.boot(crew.personal).await;
    finds(&crew, crew.personal, Records::Joined);
    let old = ran(&crew).await;
    crew.record(&old);
    finds(&crew, crew.work, Records::Moving);
    crew.leads.open(GOAL).await.unwrap();
    waits_for_work(&crew, CrewGoalWaitWhy::RecordsNotMounted).await;
    stop(&crew, crew.work).await;
    waits_for_work(&crew, CrewGoalWaitWhy::RecordsAccountStopped).await;

    // Personal is to go on now.
    crew.core.edit_card(WORK_CARD, |card| card.is_held = true);
    waits_for_work(&crew, CrewGoalWaitWhy::RecordsAccountStopped).await;
    crew.leads.open(GOAL).await.unwrap();
    waits_for_work(&crew, CrewGoalWaitWhy::RecordsNotMounted).await;
    until_up(&crew, crew.work).await;
    finds(&crew, crew.work, Records::Joined);
    crew.leads.recheck();
    goes_on_with_personal(&crew, &old).await;
    crew.stop().await;
}

/// What was said last is only on its Linux's disk then, which says how much it has.
#[tokio::test(flavor = "multi_thread")]
async fn the_next_lead_waits_for_a_longer_record_where_they_are_not_mounted() {
    let crew = joined(Setup::default()).await;
    let old = left_by_work(&crew, Records::Apart).await;
    // It does not say.
    waits_for_work(&crew, CrewGoalWaitWhy::RecordsNotMounted).await;
    has_there(&crew, crew.work, &old, 1_000_000);
    waits_for_work(&crew, CrewGoalWaitWhy::RecordsNotMounted).await;
    // An old copy keeps nobody waiting.
    has_there(&crew, crew.work, &old, 1);
    crew.leads.recheck();
    goes_on_with_personal(&crew, &old).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_is_there_but_not_found_waits_for_the_person() {
    let crew = joined(Setup::default()).await;
    let old = ran(&crew).await;
    crew.record(&old);
    for _ in 0..2 {
        // Opened, it is tried again.
        crew.leads.open(GOAL).await.unwrap();
        for _ in 0..2 {
            let work = now(&crew).await;
            finds_none(&work, &old).await;
        }
        waits(&crew, CrewGoalWaitWhy::RecordNotFound).await;
        starts_nothing(&crew).await;
    }
    work_is_free(&crew).await;

    crew.leads.open_anew(GOAL).await.unwrap();
    let (moved, _) = moved_on(&crew, &old).await;
    changed_for(&moved, TeamHandoverCause::StartedAnew);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn any_other_trouble_is_still_its_accounts() {
    let crew = joined(alone()).await;
    let old = ran(&crew).await;
    crew.record(&old);
    crew.leads.open(GOAL).await.unwrap();
    let work = now(&crew).await;
    work.claude_refused("API Error: Connection error.");
    let goal = crew.until_waiting(GOAL).await;
    assert_eq!(goal.session.as_deref(), Some(old.as_str()));
    assert!(goal.lead_changes.is_empty());
    let waiting = goal.waiting.unwrap();
    assert_eq!(waiting.reason, CrewGoalWaitReason::Unavailable);
    starts_nothing(&crew).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_was_said_after_a_clear_goes_on() {
    let crew = joined(Setup::default()).await;
    let (goal, work) = crew.answered(GOAL).await;
    crew.record(goal.session.as_deref().unwrap());
    work.lines([clear(), user("Start over"), turn_in(NEXT), turn_end("t2")]);
    until_in(&crew, NEXT).await;
    crew.record(NEXT);
    idle(&crew, &work).await;

    crew.leads.open(GOAL).await.unwrap();
    let again = now(&crew).await;
    assert_eq!(again.started_with()["session"], NEXT);
    assert_eq!(again.started_with()["isResumed"], true);
    assert!(crew.goal(GOAL).lead_changes.is_empty());
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_person_cleared_is_not_brought_back() {
    let crew = joined(Setup::default()).await;
    let (goal, work) = crew.answered(GOAL).await;
    let old = goal.session.unwrap();
    crew.record(&old);
    let kept = std::fs::read(path(&crew, &old)).unwrap();
    work.line(clear());
    settle().await;
    assert_eq!(
        crew.goal(GOAL).session.as_deref(),
        Some(old.as_str()),
        "nothing was said in the one that follows"
    );
    idle(&crew, &work).await;

    crew.leads.open(GOAL).await.unwrap();
    let (moved, next) = moved_on(&crew, &old).await;
    changed_for(&moved, TeamHandoverCause::StartedAnew);
    next.lines(hello());
    crew.leads.say(GOAL, "k1", "Start over").await.unwrap();
    entered(&next, CLEARED).await;
    assert_eq!(
        std::fs::read(path(&crew, &old)).unwrap(),
        kept,
        "its record stays as it is"
    );
    crew.stop().await;
}

/// A goal an earlier version left in the empty session Claude Code's list of sessions starts
/// beside the one it moves to the background, whose record says so at its end.
#[tokio::test(flavor = "multi_thread")]
async fn an_empty_session_gives_way_to_the_one_claude_code_moved_on_from() {
    let crew = joined(Setup::default()).await;
    let (goal, work) = crew.answered(GOAL).await;
    let old = goal.session.unwrap();
    crew.record(&old);
    let mut record = std::fs::OpenOptions::new()
        .append(true)
        .open(path(&crew, &old))
        .unwrap();
    let moved = json!({"type": "continued-in", "sessionId": old, "continuedInSessionId": NEXT});
    let after = json!({"type": "last-prompt", "sessionId": old, "lastPrompt": "Fix it"});
    writeln!(record, "{moved}\n{after}").unwrap();
    work.line(turn_in(NEXT));
    until_in(&crew, NEXT).await;
    idle(&crew, &work).await;

    crew.leads.open(GOAL).await.unwrap();
    let again = now(&crew).await;
    assert_eq!(again.started_with()["session"], old);
    assert_eq!(again.started_with()["isResumed"], true);
    let goal = crew.goal(GOAL);
    assert_eq!(goal.session.as_deref(), Some(old.as_str()));
    assert!(goal.lead_changes.is_empty(), "nothing was lost");

    // Gone back to once: found no more, it gives way to a new one.
    std::fs::remove_file(path(&crew, &old)).unwrap();
    finds_none(&again, &old).await;
    let (moved, _) = moved_on(&crew, &old).await;
    assert_ne!(moved.session.as_deref(), Some(NEXT));
    changed_for(&moved, TeamHandoverCause::RecordMissing);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_empty_session_gives_way_where_records_are_only_in_linux_too() {
    let crew = joined(Setup::default()).await;
    finds(&crew, crew.work, Records::Own);
    let (goal, work) = crew.answered(GOAL).await;
    let old = goal.session.unwrap();
    answer_in_linux(
        crew.daemon.paths.data_dir(),
        crew.work,
        &[&old, "end"],
        "{\"bytes\": 900}\n{\"type\": \"continued-in\"}\n",
    )
    .unwrap();
    work.line(turn_in(NEXT));
    until_in(&crew, NEXT).await;
    idle(&crew, &work).await;

    crew.leads.open(GOAL).await.unwrap();
    let work = now(&crew).await;
    finds_none(&work, NEXT).await;
    let again = now(&crew).await;
    assert_eq!(again.started_with()["session"], old);
    assert_eq!(again.started_with()["isResumed"], true);
    assert!(crew.goal(GOAL).lead_changes.is_empty());
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn claude_codes_list_of_sessions_is_off_in_a_goals_conversation() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.running(GOAL).await;
    let env: Vec<(String, String)> =
        serde_json::from_value(work.started_with()["env"].clone()).unwrap();
    let off = ("CLAUDE_CODE_DISABLE_AGENT_VIEW".to_owned(), "1".to_owned());
    assert!(env.contains(&off), "{env:?}");
    crew.stop().await;
}
