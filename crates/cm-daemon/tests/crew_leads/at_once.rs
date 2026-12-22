//! A person's message reaches the lead at once, whatever the goal does: in the middle of a turn,
//! while it starts, changes leads or compacts, while nothing runs it; and the goal says at once
//! what an answer waits for.

use std::time::Duration;

use cm_daemon::testing::{FakeGoal, ScriptedConversation};
use cm_proto::{CrewGoalDelayReason, CrewGoalState, CrewGoalWaitReason, TeamHandoverCause};
use serde_json::json;

use crate::common::eventually;
use crate::support::{
    Crew, GOAL, LIMIT, OTHER, Setup, WORK_CARD, entered, event, failed, failed_end, filled,
    filling, hello, read, send, settle, took, turn_end, user,
};

const WORDS: &str = "Use Postgres instead";
/// For a whole queue to go into a conversation, one message after the other: on a busy machine
/// longer than any one thing takes.
const QUEUE_WAIT: Duration = Duration::from_secs(60);

fn reason(goal: &FakeGoal) -> Option<CrewGoalDelayReason> {
    goal.delay.as_ref().map(|delay| delay.reason)
}

fn times(conversation: &ScriptedConversation) -> usize {
    filled(conversation)
        .iter()
        .filter(|text| text.contains(WORDS))
        .count()
}

fn is_enter(typed: &str) -> bool {
    typed == "Type(\"\\r\")"
}

fn presses(conversation: &ScriptedConversation) -> usize {
    conversation
        .typed()
        .iter()
        .filter(|typed| typed.as_str() == "Type(\"\\u{2}\")")
        .count()
}

/// Sent to the goal, to its conversation, or one each way: whichever comes first, both go in at
/// once, long before a fill nobody answered would be given up.
#[tokio::test(flavor = "multi_thread")]
async fn two_messages_in_quick_succession_both_go_in() {
    for to_goal in [[true, false], [true, true], [false, false]] {
        let crew = Crew::start(Setup::default()).await;
        let (goal, work) = crew.mid_turn(GOAL).await;
        let chat = goal.chat.unwrap();
        let _plugin = filling(&work);
        for (to_goal, (key, words)) in to_goal.into_iter().zip([("k1", "one"), ("k2", "two")]) {
            if to_goal {
                crew.leads.say(GOAL, key, words).await.unwrap();
            } else {
                send(&crew, &chat, key, words).await;
            }
        }
        let entered = async || {
            let words: Vec<String> = filled(&work).split_off(1);
            let enters = work.typed().iter().filter(|typed| is_enter(typed)).count();
            let has = |word: &str| words.iter().any(|filled| filled.contains(word));
            has("one") && has("two") && enters == 1 + words.len()
        };
        let both = tokio::time::timeout(Duration::from_secs(3), async {
            while !entered().await {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        });
        both.await.unwrap_or_else(|_| {
            panic!(
                "{to_goal:?}: both go in: {:?} {:?}",
                filled(&work),
                work.typed()
            )
        });
        crew.stop().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_during_a_command_is_read_without_the_turn_being_stopped() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.mid_turn(GOAL).await;
    work.line(event(
        json!({ "kind": "tool_start", "id": "c1", "tool": "Bash",
        "input": { "command": "make" }, "agent": null }),
    ));
    send(&crew, &goal.chat.unwrap(), "k1", WORDS).await;
    entered(&work, WORDS).await;
    work.line(user(WORDS));
    eventually(|| async { presses(&work) == 1 }).await;
    work.lines([
        event(
            json!({ "kind": "tool_end", "id": "c1", "isError": false, "text": "", "agent": null,
            "task": { "id": "b1", "name": "make", "kind": "shell" }, "worktree": null }),
        ),
        read(WORDS),
        event(json!({ "kind": "text", "turn": "t1", "block": "1.0", "text": "Postgres, then." })),
    ]);
    settle().await;
    assert!(work.sent("abort").is_empty());
    assert_eq!(presses(&work), 1);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_persons_message_goes_ahead_of_news() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.mid_turn(GOAL).await;
    // Something in the terminal holds the box meanwhile.
    work.line(event(
        json!({ "kind": "attention", "reason": "permission", "message": "m",
        "skipped": false }),
    ));
    crew.core.add_news(GOAL, 41, "[Crew] a task is done");
    crew.leads.news(GOAL);
    settle().await;
    send(&crew, &goal.chat.unwrap(), "k1", WORDS).await;
    settle().await;
    assert_eq!(filled(&work).len(), 1, "only the first message");
    work.line(event(
        json!({ "kind": "text", "turn": "t1", "block": "0.1", "text": "on" }),
    ));
    entered(&work, WORDS).await;
    entered(&work, "a task is done").await;
    let order: Vec<String> = filled(&work).into_iter().skip(1).collect();
    assert!(
        order[0].contains(WORDS) && order[1].contains("a task is done"),
        "{order:?}"
    );
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_to_a_running_goal_goes_into_its_turn() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    crew.leads.say(GOAL, "k1", WORDS).await.unwrap();
    crew.leads.say(GOAL, "k1", WORDS).await.unwrap();
    entered(&work, WORDS).await;
    work.lines([user(WORDS), read(WORDS)]);
    settle().await;
    work.line(turn_end("t1"));
    settle().await;
    assert_eq!(times(&work), 1, "one key, one message");
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_to_an_idle_goal_takes_it_up_at_once() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, _work) = crew.answered(GOAL).await;
    let chat = goal.chat.unwrap();
    crew.until_idle(GOAL).await;
    let began = std::time::Instant::now();
    crew.leads.say(GOAL, "k1", WORDS).await.unwrap();
    assert!(
        began.elapsed() < Duration::from_secs(2),
        "no waiting for it"
    );
    let starting = crew
        .until(GOAL, "starting", |goal| {
            goal.state == CrewGoalState::Starting && goal.chat.is_some()
        })
        .await;
    assert_eq!(starting.lead, Some(crew.work));
    let again = crew.conversation(&chat).await;
    // Its Linux boots for longer than a moment: the goal says so.
    let slow = crew
        .until(GOAL, "said to be booting", |goal| goal.delay.is_some())
        .await;
    assert_eq!(reason(&slow), Some(CrewGoalDelayReason::Linux));
    assert_eq!(slow.delay.unwrap().worker.unwrap().name, "Work");
    crew.boot(crew.work).await;
    crew.until(GOAL, "said to start Claude Code", |goal| {
        reason(goal) == Some(CrewGoalDelayReason::Claude)
    })
    .await;
    again.lines(hello());
    let running = crew.until_running(GOAL).await;
    assert_eq!(running.delay, None);
    entered(&again, WORDS).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_while_the_goal_waits_says_why_at_once_and_goes_in_later() {
    let crew = Crew::start(Setup {
        has_personal: false,
        ..Setup::default()
    })
    .await;
    crew.answered(GOAL).await;
    crew.until_idle(GOAL).await;
    crew.core.edit_card(WORK_CARD, |card| card.is_held = true);
    crew.leads.say(GOAL, "k1", WORDS).await.unwrap();
    let waiting = crew.until_waiting(GOAL).await;
    assert_eq!(waiting.waiting.unwrap().reason, CrewGoalWaitReason::Held);
    crew.core.edit_card(WORK_CARD, |card| card.is_held = false);
    crew.leads.recheck();
    let goal = crew.until_on(GOAL, crew.work).await;
    let again = crew.conversation(goal.chat.as_ref().unwrap()).await;
    again.lines(hello());
    entered(&again, WORDS).await;
    crew.stop().await;
}

/// What the person said to a goal nothing runs is shown on it, over a restart too, until it goes
/// into a conversation.
#[tokio::test(flavor = "multi_thread")]
async fn messages_in_no_conversation_yet_are_shown_on_the_goal() {
    let crew = Crew::start(Setup {
        has_personal: false,
        ..Setup::default()
    })
    .await;
    crew.core.edit_card(WORK_CARD, |card| card.is_held = true);
    crew.start_goal(GOAL, "Fix the login page").await;
    crew.leads.say(GOAL, "k1", &"x".repeat(900)).await.unwrap();
    crew.leads.say(GOAL, "k2", WORDS).await.unwrap();
    let shown = |goal: &FakeGoal| -> Vec<(String, usize)> {
        goal.waiting_messages
            .iter()
            .map(|message| (message.key.clone(), message.text.chars().count()))
            .collect()
    };
    let expected = [
        ("first".to_owned(), 18),
        ("k1".to_owned(), 500),
        ("k2".to_owned(), WORDS.len()),
    ];
    crew.until(GOAL, "showing them", |goal| shown(goal) == expected)
        .await;
    crew.core
        .edit_goal(GOAL, |goal| goal.waiting_messages.clear());
    let crew = crew.restarted().await;
    crew.until(GOAL, "showing them again", |goal| shown(goal) == expected)
        .await;
    crew.core.edit_card(WORK_CARD, |card| card.is_held = false);
    crew.leads.recheck();
    let goal = crew.until_on(GOAL, crew.work).await;
    crew.until(GOAL, "with none left", |goal| {
        goal.waiting_messages.is_empty()
    })
    .await;
    // Not taken before its account stops: they wait again.
    let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
    work.account_stopping();
    crew.until_idle(GOAL).await;
    crew.until(GOAL, "showing them once more", |goal| {
        shown(goal) == expected
    })
    .await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_refused_as_full_may_be_sent_again_and_a_command_never() {
    let crew = Crew::start(Setup {
        has_personal: false,
        ..Setup::default()
    })
    .await;
    crew.core.edit_card(WORK_CARD, |card| card.is_held = true);
    crew.start_goal(GOAL, "Fix the login page").await;
    for index in 0..32 {
        let key = format!("k{index}");
        crew.leads
            .say(GOAL, &key, &format!("m{index}"))
            .await
            .unwrap();
    }
    for _ in 0..2 {
        let full = crew.leads.say(GOAL, "late", WORDS).await.unwrap_err();
        assert_eq!(full.param("reason"), Some("queue_full"));
    }
    let command = crew.leads.say(GOAL, "c1", " /compact").await.unwrap_err();
    assert_eq!(command.param("reason"), Some("command"));
    crew.core.edit_card(WORK_CARD, |card| card.is_held = false);
    crew.leads.recheck();
    let goal = crew.until_on(GOAL, crew.work).await;
    let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
    work.lines(hello());
    entered(&work, "Fix the login page").await;
    work.lines(took("t1", "Fix the login page"));
    // Room again: under the same key it is taken now.
    tokio::time::timeout(QUEUE_WAIT, async {
        while crew.leads.say(GOAL, "late", WORDS).await.is_err() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("room for it in time");
    crew.stop().await;
}

/// Kept before words were held to what a conversation takes, they go in all the same, and what
/// was said after them.
#[tokio::test(flavor = "multi_thread")]
async fn words_a_conversation_would_refuse_hold_nothing_up() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.answered(GOAL).await;
    crew.leads.say(GOAL, "k1", "ring\u{7}\r\nit").await.unwrap();
    entered(&work, "ring\nit").await;
    work.lines(took("t2", "ring\nit"));
    work.line(turn_end("t2"));
    crew.leads.say(GOAL, "k2", WORDS).await.unwrap();
    entered(&work, WORDS).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_to_a_lead_at_its_limit_goes_to_the_next_one() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.answered(GOAL).await;
    crew.record(goal.session.as_deref().unwrap());
    work.lines(failed("t2", WORDS, LIMIT));
    let moved = crew.until_on(GOAL, crew.personal).await;
    let delay = moved.delay.unwrap();
    assert_eq!(delay.reason, CrewGoalDelayReason::Handover);
    assert_eq!(delay.worker.unwrap().name, "Work");
    assert_eq!(delay.cause, Some(TeamHandoverCause::FiveHourLimit));
    let personal = crew.conversation(moved.chat.as_ref().unwrap()).await;
    personal.lines(hello());
    // The message is the conversation's last; the next lead goes on from it.
    entered(&personal, "Continue where you left off.").await;
    assert_eq!(crew.until_running(GOAL).await.delay, None);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_said_while_a_lead_takes_the_goal_up_goes_in_behind_its_line() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.mid_turn(GOAL).await;
    crew.record(goal.session.as_deref().unwrap());
    work.line(failed_end("t1", LIMIT));
    crew.leads.say(GOAL, "k1", WORDS).await.unwrap();
    let moved = crew.until_on(GOAL, crew.personal).await;
    let personal = crew.conversation(moved.chat.as_ref().unwrap()).await;
    personal.lines(hello());
    let line = entered(&personal, "[Pilot handed over from 駕駛員").await;
    if !line.contains(WORDS) {
        personal.lines(took("t2", &line));
        entered(&personal, WORDS).await;
        personal.lines([user(WORDS), read(WORDS)]);
    }
    settle().await;
    assert_eq!(times(&personal), 1);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_compaction_is_said_while_it_lasts() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    work.line(event(json!({ "kind": "compact", "isOn": true })));
    crew.until(GOAL, "said to compact", |goal| {
        reason(goal) == Some(CrewGoalDelayReason::Compacting)
    })
    .await;
    work.line(event(json!({ "kind": "compact", "isOn": false })));
    crew.until(GOAL, "done compacting", |goal| goal.delay.is_none())
        .await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_archived_goal_and_a_goal_that_is_gone_take_no_message() {
    let crew = Crew::start(Setup::default()).await;
    crew.answered(GOAL).await;
    crew.core.edit_goal(GOAL, |goal| goal.is_archived = true);
    crew.leads.archive(GOAL);
    crew.until_idle(GOAL).await;
    assert!(crew.leads.say(GOAL, "k1", WORDS).await.is_err());
    assert!(crew.leads.say(OTHER, "k1", WORDS).await.is_err());
    crew.stop().await;
}

/// Twelve seconds unread: one stop, and the message is the next prompt.
#[tokio::test(flavor = "multi_thread")]
async fn a_long_thought_is_stopped_for_the_person_once() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.mid_turn(GOAL).await;
    send(&crew, &goal.chat.unwrap(), "k1", WORDS).await;
    entered(&work, WORDS).await;
    work.line(user(WORDS));
    tokio::time::timeout(Duration::from_secs(15), async {
        while work.sent("abort").is_empty() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("stopped");
    assert!(work.sent("abort")[0]["note"].is_string());
    work.lines([
        event(json!({ "kind": "turn_end", "turn": "t1", "reason": "aborted", "detail": "" })),
        event(json!({ "kind": "turn_start", "turn": "t2" })),
        read(WORDS),
        turn_end("t2"),
    ]);
    settle().await;
    assert_eq!(work.sent("abort").len(), 1);
    assert_eq!(times(&work), 1);
    crew.stop().await;
}
