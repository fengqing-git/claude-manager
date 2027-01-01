//! A goal's conversation left for a new one: asked for by the person, or its record too large for
//! Claude Code to take up again, read before a resume, after a compaction and when the lead could
//! not get ready; one only large is left ahead, once its lead wrote a handover note. So too where
//! Claude Code asks whose it is, with nobody there to answer. The earlier record stays as it is.

use std::io::{Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::time::Duration;

use cm_daemon::testing::{FakeGoal, ScriptedConversation};
use cm_proto::{CrewGoalDelayReason, CrewGoalWaitReason, TeamHandoverCause};
use serde_json::json;

use crate::support::{
    Crew, GOAL, Setup, entered, event, filled, filled_with, hello, read, said, settle, took,
    turn_end, until_closed,
};

/// Past the size a conversation is taken up at, and past the one the person is told from.
const OVER: u64 = 1_100_000_000;
const LARGE: u64 = 600_000_000;
const SUMMARY: &str = "The login form is done; the tests are next.";
const TOO_LARGE: &str = "[Pilot conversation started anew: the earlier one grew too large";
const ASKED: &str = "[Pilot conversation started anew: the user asked for a new one]";
const LEFT_AHEAD: &str = "[Pilot conversation started anew: the earlier one grew large, so it was";

pub fn path(crew: &Crew, session: &str) -> PathBuf {
    crew.daemon
        .home()
        .join(".claude/projects")
        .join(cm_conversations::project_key(&crew.folder()))
        .join(format!("{session}.jsonl"))
}

/// Grows the record of `session` to `bytes` (a sparse file), ending with a compaction summary as
/// Claude Code writes one; answers its length.
fn grow(crew: &Crew, session: &str, bytes: u64) -> u64 {
    crew.record(session);
    let summary = json!({
        "type": "user",
        "isCompactSummary": true,
        "message": {"role": "user", "content": SUMMARY},
    });
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .open(path(crew, session))
        .unwrap();
    file.set_len(bytes).unwrap();
    file.seek(SeekFrom::End(0)).unwrap();
    writeln!(file, "\n{summary}").unwrap();
    file.metadata().unwrap().len()
}

/// The goal once it is on a conversation other than `old`, and that conversation.
pub async fn moved_on(crew: &Crew, old: &str) -> (FakeGoal, ScriptedConversation) {
    let goal = crew
        .until(GOAL, "on a new conversation", |goal| {
            goal.session.as_deref() != Some(old) && goal.chat.is_some()
        })
        .await;
    let chat = goal.chat.clone().unwrap();
    assert_eq!(Some(chat.session.as_str()), goal.session.as_deref());
    let conversation = crew.conversation(&chat).await;
    assert_eq!(conversation.started_with()["isResumed"], false);
    (goal, conversation)
}

pub fn changed_for(goal: &FakeGoal, cause: TeamHandoverCause) {
    let change = goal.lead_changes.last().unwrap();
    assert_eq!(change.cause, Some(cause));
    assert!(change.context_lost);
    assert_eq!(change.from.as_ref().unwrap().name, change.to.name);
}

/// Takes the idle goal up again; the conversation resumed.
async fn resumed(crew: &Crew, work: &ScriptedConversation) -> ScriptedConversation {
    until_closed(work).await;
    crew.leads.open(GOAL).await.unwrap();
    // Opening waits only so long for the lead to start.
    let opened = crew.until_on(GOAL, crew.work).await;
    let chat = opened.chat.unwrap();
    loop {
        let found = crew.conversation(&chat).await;
        if !found.is_closed() {
            assert_eq!(found.started_with()["isResumed"], true);
            return found;
        }
        settle().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_record_too_large_to_take_up_goes_on_in_a_new_conversation() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.answered(GOAL).await;
    let old = goal.session.unwrap();
    work.ended();
    crew.until_idle(GOAL).await;
    let length = grow(&crew, &old, OVER);

    crew.leads.open(GOAL).await.unwrap();
    let (moved, next) = moved_on(&crew, &old).await;
    changed_for(&moved, TeamHandoverCause::RecordTooLarge);
    assert_eq!(moved.record, None, "the new record starts small");
    next.lines(hello());
    // Quiet, the brief goes along with what the person says.
    crew.leads.say(GOAL, "k1", "How far is it?").await.unwrap();
    let brief = entered(&next, TOO_LARGE).await;
    assert!(brief.contains(SUMMARY), "{brief}");
    assert_eq!(
        std::fs::metadata(path(&crew, &old)).unwrap().len(),
        length,
        "the old record is kept"
    );
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_person_has_the_lead_go_on_in_a_new_conversation_after_the_turn() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.mid_turn(GOAL).await;
    let old = goal.session.unwrap();
    crew.record(&old);

    crew.leads.open_anew(GOAL).await.unwrap();
    settle().await;
    assert!(!work.is_closed(), "the turn under way ends first");
    work.line(turn_end("t1"));
    let (moved, next) = moved_on(&crew, &old).await;
    until_closed(&work).await;
    changed_for(&moved, TeamHandoverCause::StartedAnew);
    next.lines(hello());
    entered(&next, ASKED).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_record_grown_too_large_is_left_once_the_turn_ends() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.mid_turn(GOAL).await;
    let old = goal.session.unwrap();
    grow(&crew, &old, OVER);

    work.line(event(json!({ "kind": "compact", "isOn": true })));
    crew.until(GOAL, "said to compact", |goal| {
        goal.delay
            .as_ref()
            .is_some_and(|delay| delay.reason == CrewGoalDelayReason::Compacting)
    })
    .await;
    work.line(event(json!({ "kind": "compact", "isOn": false })));
    crew.until(GOAL, "said how large its record is", |goal| {
        goal.record
            .is_some_and(|record| record.bytes > record.limit)
    })
    .await;
    settle().await;
    assert!(!work.is_closed(), "the turn under way ends first");
    work.line(turn_end("t1"));
    let (moved, _) = moved_on(&crew, &old).await;
    changed_for(&moved, TeamHandoverCause::RecordTooLarge);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_large_record_is_left_ahead_once_its_lead_wrote_a_note() {
    let note = "Half of the form is done; the user wants Safari checked.";
    let crew = Crew::start(Setup::default()).await;
    crew.leads.time_notes(Duration::from_secs(60));
    crew.core
        .set_page("Tasks at work:\n- t0001 “Login form” (Codex): working");
    let (goal, work) = crew.answered(GOAL).await;
    let old = goal.session.unwrap();
    grow(&crew, &old, LARGE);

    // Read again after a compaction.
    work.line(event(json!({ "kind": "compact", "isOn": true })));
    crew.until(GOAL, "said to compact", |goal| {
        goal.delay
            .as_ref()
            .is_some_and(|delay| delay.reason == CrewGoalDelayReason::Compacting)
    })
    .await;
    work.line(event(json!({ "kind": "compact", "isOn": false })));
    let ask = entered(&work, "reply with a short handover note").await;
    assert!(ask.contains("has grown large"), "{ask}");
    assert!(!work.is_closed(), "it waits for the note");
    work.lines(took("t2", &ask));
    work.line(said("t2", note));
    work.line(turn_end("t2"));

    let (moved, next) = moved_on(&crew, &old).await;
    changed_for(&moved, TeamHandoverCause::RecordTooLarge);
    next.lines(hello());
    crew.leads.say(GOAL, "k1", "How far is it?").await.unwrap();
    let brief = entered(&next, LEFT_AHEAD).await;
    for words in [SUMMARY, note, "Tasks at work:"] {
        assert!(brief.contains(words), "{words}: {brief}");
    }
    let summary_at = brief.find(SUMMARY).unwrap();
    assert!(summary_at < brief.find(note).unwrap(), "{brief}");
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lead_not_ready_on_a_record_too_large_gets_a_new_conversation_by_itself() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.answered(GOAL).await;
    let old = goal.session.unwrap();
    crew.record(&old);
    work.ended();
    crew.until_idle(GOAL).await;
    let again = resumed(&crew, &work).await;

    // Read only once its Linux runs, say.
    grow(&crew, &old, OVER);
    again.claude_stuck();
    let (moved, _) = moved_on(&crew, &old).await;
    changed_for(&moved, TeamHandoverCause::RecordTooLarge);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lead_not_ready_says_how_large_and_the_person_starts_anew() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.answered(GOAL).await;
    let old = goal.session.unwrap();
    crew.record(&old);
    work.ended();
    crew.until_idle(GOAL).await;
    let again = resumed(&crew, &work).await;

    // A build without optimizations is slow to look through so large a one before it starts.
    grow(&crew, &old, LARGE);
    again.claude_stuck();
    let waiting = crew.until_waiting(GOAL).await;
    assert_eq!(
        waiting.waiting.as_ref().unwrap().reason,
        CrewGoalWaitReason::ClaudeNotReady
    );
    let record = waiting.record.unwrap();
    assert!(
        record.bytes > LARGE && record.bytes < record.limit,
        "{record:?}"
    );
    assert_eq!(waiting.session.as_deref(), Some(old.as_str()));

    crew.leads.open_anew(GOAL).await.unwrap();
    let (moved, next) = moved_on(&crew, &old).await;
    changed_for(&moved, TeamHandoverCause::StartedAnew);
    next.lines(hello());
    entered(&next, ASKED).await;
    crew.stop().await;
}

/// `asked`, taken up from `old`, asks whose its conversation is: the goal goes on in a new one,
/// which gets what the person `said` once.
async fn goes_on_in_a_new_one(crew: &Crew, asked: &ScriptedConversation, old: &str, said: &str) {
    let (moved, next) = moved_on(crew, old).await;
    until_closed(asked).await;
    assert_eq!(
        moved.lead_changes.last().map(|change| (
            change.context_lost,
            change.from.as_ref().map(|from| from.name.clone()) == Some(change.to.name.clone())
        )),
        Some((true, true)),
        "{:?}",
        moved.lead_changes
    );
    next.lines(hello());
    // The person's words follow the brief, in the same message or the next.
    let brief = entered(&next, "Goal: Fix the login page").await;
    next.lines(took("t2", &brief));
    if !brief.contains(said) {
        let after = entered(&next, said).await;
        next.line(read(&after));
    }
    settle().await;
    let told: Vec<String> = filled(&next)
        .into_iter()
        .filter(|text| text.contains(said))
        .collect();
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].matches(said).count(), 1, "{told:?}");
    assert!(
        !asked.typed().iter().any(|typed| typed.contains("\\r")),
        "the question is the person's"
    );
    let now = crew.goal(GOAL);
    assert_eq!(now.session, moved.session, "it stays in that one");
}

/// As a gateway's token may take up what the account's sign-in wrote.
#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_asked_whose_it_is_goes_on_in_a_new_one_with_what_the_person_said() {
    const SAID: &str = "How far is it?";
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.answered(GOAL).await;
    let old = goal.session.unwrap();
    crew.record(&old);
    work.ended();
    crew.until_idle(GOAL).await;
    let asked = resumed(&crew, &work).await;
    crew.leads.say(GOAL, "k1", SAID).await.unwrap();

    asked.asks_whose();
    // Its plugin links while the question shows, as 2.1.358's does.
    asked.lines(hello());
    goes_on_in_a_new_one(&crew, &asked, &old, SAID).await;
    crew.stop().await;
}

/// The plugin links and is given the message before the question is seen: 2.1.358's takes none
/// while it shows.
#[tokio::test(flavor = "multi_thread")]
async fn a_question_seen_late_takes_back_what_was_on_its_way() {
    const SAID: &str = "How far is it?";
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.answered(GOAL).await;
    let old = goal.session.unwrap();
    crew.record(&old);
    work.ended();
    crew.until_idle(GOAL).await;
    let asked = resumed(&crew, &work).await;
    asked.lines(hello());
    crew.leads.say(GOAL, "k1", SAID).await.unwrap();
    let fill = filled_with(&asked, SAID).await;
    asked.line(event(json!({
        "kind": "prompt_filled", "requestId": fill["requestId"],
        "isFilled": false, "refusal": "dialog",
    })));

    asked.asks_whose();
    goes_on_in_a_new_one(&crew, &asked, &old, SAID).await;
    crew.stop().await;
}
