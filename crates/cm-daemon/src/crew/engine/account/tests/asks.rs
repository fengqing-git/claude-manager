//! Who watches a member's conversation, and what it asks.

use super::*;

#[tokio::test]
async fn it_says_when_someone_watches_and_clear_is_another_session() {
    let member = Member::new();
    let (mut run, conversation) = member.started(fresh("Do it")).await;
    takes(&conversation, "Do it").await;
    let opening = OpenChat {
        chat: conversation.chat(),
        epoch: None,
        after: None,
    };
    let window = member
        .world
        .chat
        .open(Viewer::daemon(), opening)
        .await
        .unwrap();
    run.until("a window", |output| matches!(output, Output::Watched(true)))
        .await;
    drop(window);
    run.until("nobody", |output| matches!(output, Output::Watched(false)))
        .await;
    conversation.line(event(
        json!({ "kind": "command_output", "name": "clear", "args": "", "text": "" }),
    ));
    let next = "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    conversation.line(event(
        json!({ "kind": "turn_start", "turn": "t2", "session": next }),
    ));
    run.until(
        "another session",
        |output| matches!(output, Output::Session(session) if session == next),
    )
    .await;
    assert!(member.world.chat.hidden.is_hidden(next));
    // Both are the goal's for good, the first from before it ran.
    let first = conversation.started_with()["session"].clone();
    let kept = member.world.kept.lock().unwrap().clone().unwrap();
    let goal = || "o1a2b3".to_owned();
    assert_eq!(
        kept,
        [
            (goal(), first.as_str().unwrap().to_owned()),
            (goal(), next.to_owned())
        ]
    );
}

#[tokio::test]
async fn a_question_dialog_is_asked_and_answered_by_the_next_message() {
    let member = Member::new();
    let (mut run, conversation) = member.started(fresh("Do it")).await;
    takes(&conversation, "Do it").await;
    conversation.lines([
        turn_start("t1"),
        json!({ "type": "permission", "id": "p1", "kind": "question", "tool": "AskUserQuestion", "input": { "questions": [
            { "question": "Which one?", "header": "Pick", "multiSelect": false, "options": [
                { "label": "A", "description": "a" }, { "label": "B", "description": "b" },
            ] },
        ] }, "suggestions": [], "toolUseId": "c9" }),
    ]);
    let asked = run
        .until("a question", |output| {
            matches!(output, Output::Asked { .. })
        })
        .await;
    let Output::Asked { text, options, .. } = asked else {
        unreachable!();
    };
    assert_eq!(
        (text.as_str(), &options[..]),
        ("Which one?", &["A".to_owned(), "B".to_owned()][..])
    );
    run.send(message("m1", "B"), false).await;
    run.delivered("m1").await;
}

#[tokio::test]
async fn what_only_the_terminal_can_answer_is_asked_once() {
    let member = Member::new();
    let (mut run, conversation) = member.started(fresh("Do it")).await;
    takes(&conversation, "Do it").await;
    conversation.lines([
        turn_start("t1"),
        event(json!({ "kind": "attention", "reason": "elicitation", "message": "m", "skipped": false })),
    ]);
    run.until("a question", |output| {
        matches!(
            output,
            Output::Needs {
                kind: CrewQuestionKind::Terminal,
                ..
            }
        )
    })
    .await;
    conversation.lines([says("t1", "Thanks."), turn_end("t1", "answer", "")]);
    assert_eq!(run.turn_ended().await.as_deref(), Some("Thanks."));
    run.input.send(Input::Stop).await.unwrap();
    let (_, rest) = run.ended().await;
    assert!(
        !rest
            .iter()
            .any(|output| matches!(output, Output::Needs { .. } | Output::Asked { .. }))
    );
}
