//! A turn that Claude Code cuts short by itself, for a message that came in before its answer
//! began, is no stop by anyone: the next turn goes on with both.

use super::*;

fn cut(turn: &str) -> Value {
    event(
        json!({ "kind": "turn_end", "turn": turn, "reason": "aborted", "detail": "", "isCut": true }),
    )
}

fn read(words: &str) -> Value {
    event(json!({ "kind": "user_read", "text": words }))
}

/// Someone looks on: whoever stopped a turn by hand is waited for then.
#[tokio::test]
async fn a_turn_cut_short_for_the_message_behind_it_is_no_stop() {
    for is_read_first in [true, false] {
        let member = Member::new();
        let (mut run, conversation) = member.started(fresh("Do it")).await;
        takes(&conversation, "Do it").await;
        let opening = OpenChat {
            chat: conversation.chat(),
            epoch: None,
            after: None,
        };
        let _window = member
            .world
            .chat
            .open(Viewer::daemon(), opening)
            .await
            .unwrap();
        run.until("a window", |output| matches!(output, Output::Watched(true)))
            .await;
        conversation.line(turn_start("t1"));
        run.send(message("m1", "the docs too"), false).await;
        takes(&conversation, "the docs too").await;
        conversation.lines(if is_read_first {
            [read("the docs too"), cut("t1")]
        } else {
            [cut("t1"), read("the docs too")]
        });
        conversation.lines([
            turn_start("t2"),
            says("t2", "Both."),
            turn_end("t2", "answer", ""),
        ]);
        run.delivered("m1").await;
        assert_eq!(run.turn_ended().await.as_deref(), Some("Both."));
    }
}

/// The task tries again by itself, as after an answer that broke off.
#[tokio::test]
async fn with_no_turn_after_it_the_member_goes_on_by_itself() {
    let member = Member::new();
    let (run, conversation) = member.started(fresh("Do it")).await;
    takes(&conversation, "Do it").await;
    conversation.lines([turn_start("t1"), cut("t1")]);
    // It is waited for a while.
    tokio::time::pause();
    let (end, _) = run.ended().await;
    assert!(matches!(end, End::Transient { .. }), "{end:?}");
}
