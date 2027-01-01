//! What a turn said may be told anew once it is over, as Codex's question in passing is when the
//! next message goes past it: that is no answer of the turn under way then.

use cm_model::Provider;

use super::over::at_work;
use super::*;

/// With the clock stopped, a moment passes only once the run has nothing left to hear.
async fn is_heard() {
    tokio::time::sleep(Duration::from_millis(10)).await;
}

/// `turn` begins, says `words`, if any, and ends.
fn turn(conversation: &ScriptedConversation, turn: &str, words: Option<&str>) {
    conversation.line(turn_start(turn));
    conversation.lines(words.map(|words| says(turn, words)));
    conversation.line(turn_end(turn, "answer", ""));
}

#[tokio::test]
async fn an_earlier_turns_words_are_not_what_came_of_a_silent_one() {
    let (_member, mut run, conversation) = at_work(Provider::Codex).await;
    tokio::time::pause();
    conversation.lines([says("t1", "Which colour?"), turn_end("t1", "answer", "")]);
    assert_eq!(run.turn_ended().await.as_deref(), Some("Which colour?"));
    conversation.line(says("t1", " Blue?"));
    turn(&conversation, "t2", None);
    assert_eq!(run.turn_ended().await, None);
}

/// Its program broke off, and another goes on with the conversation in a log of its own.
#[tokio::test]
async fn nor_are_those_of_a_turn_that_was_over_before_it_was_followed() {
    let (_member, mut run, conversation) = at_work(Provider::Codex).await;
    tokio::time::pause();
    conversation.broke_off();
    conversation.lines(ready_and_hello());
    turn(&conversation, "t2", Some("Which colour?"));
    is_heard().await;
    conversation.line(says("t2", " Blue?"));
    turn(&conversation, "t3", None);
    assert_eq!(run.turn_ended().await, None);
}

#[tokio::test]
async fn in_another_log_the_rows_are_numbered_from_the_start() {
    let (_member, mut run, conversation) = at_work(Provider::Codex).await;
    tokio::time::pause();
    conversation.lines([says("t1", "Half of it."), turn_end("t1", "answer", "")]);
    assert_eq!(run.turn_ended().await.as_deref(), Some("Half of it."));
    conversation.broke_off();
    is_heard().await;
    conversation.lines(ready_and_hello());
    turn(&conversation, "t2", Some("Done."));
    assert_eq!(run.turn_ended().await.as_deref(), Some("Done."));
}
