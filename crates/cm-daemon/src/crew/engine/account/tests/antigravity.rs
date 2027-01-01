//! An account's Antigravity at work: what of its turns' ends differs from the others'.

use cm_model::Provider;
use cm_proto::chat::notice;
use cm_proto::{CrewSpeaker, ErrorCode, ProviderProblem};
use pretty_assertions::assert_eq;

use super::super::super::Message;
use super::super::super::frame::CONTINUE;
use super::super::antigravity::DENIED;
use super::*;

/// In the first turn of its task.
async fn at_work() -> (Member, Running, ScriptedConversation) {
    let member = Member::new();
    let worker = TeamMemberRef::of(member.account, Provider::Antigravity);
    let spec = member.lab.spec(worker, fresh("Do it"));
    let (run, conversation) = member.started_as(spec).await;
    takes(&conversation, "Do it").await;
    conversation.line(turn_start("t1"));
    (member, run, conversation)
}

fn denied(conversation: &ScriptedConversation) {
    conversation.notice(notice::TURN_STOPPED_BY_DENIAL, &[]);
    conversation.line(turn_end("t1", "aborted", ""));
}

/// Somebody looks at the conversation until what this returns is dropped.
async fn watched(
    member: &Member,
    run: &mut Running,
    conversation: &ScriptedConversation,
) -> impl Sized + use<> {
    let opening = OpenChat {
        chat: conversation.chat(),
        epoch: None,
        after: None,
    };
    let window = member.world.chat.open(Viewer::daemon(), opening).await;
    run.until("a window", |output| matches!(output, Output::Watched(true)))
        .await;
    window.unwrap()
}

/// The end of the run, once its first turn failed with a notice of those `params`.
async fn fails(params: &[(&str, &str)]) -> End {
    let (_member, run, conversation) = at_work().await;
    conversation.notice(notice::TURN_ERROR, params);
    conversation.line(turn_end("t1", "error", ""));
    run.ended().await.0
}

#[tokio::test]
async fn it_works_and_hands_over_what_it_said_as_the_others_do() {
    let (member, mut run, conversation) = at_work().await;
    assert_eq!(member.world.agys.readied(), [member.account]);
    conversation.lines([says("t1", "All done."), turn_end("t1", "answer", "")]);
    assert_eq!(run.turn_ended().await.as_deref(), Some("All done."));
    run.input.send(Input::Stop).await.unwrap();
    assert_eq!(run.ended().await.0, End::Stopped);
}

/// Nobody sees a card in a member's conversation: what the person said goes in as it starts.
#[tokio::test]
async fn it_is_told_that_it_may_work_in_its_worktree_where_the_person_said_so() {
    for trusts_folder in [false, true] {
        let member = Member::new();
        let worker = TeamMemberRef::of(member.account, Provider::Antigravity);
        let spec = RunSpec {
            trusts_folder,
            ..member.lab.spec(worker, fresh("Do it"))
        };
        let (run, conversation) = member.started_as(spec).await;
        assert_eq!(conversation.trusts_folder(), trusts_folder);
        run.input.send(Input::Stop).await.unwrap();
        assert_eq!(run.ended().await.0, End::Stopped);
    }
}

/// Its program ends the whole turn with a no. The task is neither done nor stopped by that.
#[tokio::test]
async fn it_goes_on_after_the_persons_no() {
    let (_member, mut run, conversation) = at_work().await;
    denied(&conversation);
    takes(&conversation, DENIED).await;
    conversation.lines([
        turn_start("t2"),
        says("t2", "Done without it."),
        turn_end("t2", "answer", ""),
    ]);
    assert_eq!(
        run.turn_ended().await.as_deref(),
        Some("Done without it."),
        "the turn that was turned down is no turn's end to anybody"
    );
    run.input.send(Input::Stop).await.unwrap();
    assert_eq!(run.ended().await.0, End::Stopped);
}

/// Another program goes on with the conversation, not with the turn. Nobody stopped that, so it is
/// not left to whoever looks at the conversation.
#[tokio::test]
async fn it_goes_on_after_its_program_was_gone_in_a_turn() {
    let (member, mut run, conversation) = at_work().await;
    let window = watched(&member, &mut run, &conversation).await;
    conversation.notice(notice::TURN_INTERRUPTED, &[]);
    conversation.line(turn_end("t1", "aborted", ""));
    takes(&conversation, CONTINUE).await;
    conversation.lines([
        turn_start("t2"),
        says("t2", "All done."),
        turn_end("t2", "answer", ""),
    ]);
    assert_eq!(run.turn_ended().await.as_deref(), Some("All done."));
    drop(window);
    run.input.send(Input::Stop).await.unwrap();
    assert_eq!(run.ended().await.0, End::Stopped);
}

/// Its program is gone in `turn`, which nobody stopped.
fn is_gone_in(conversation: &ScriptedConversation, turn: &str) {
    conversation.notice(notice::TURN_INTERRUPTED, &[]);
    conversation.line(turn_end(turn, "aborted", ""));
}

fn times_told_to_go_on(conversation: &ScriptedConversation) -> usize {
    let filled = fills(conversation);
    let texts = filled.iter().filter_map(|fill| fill["text"].as_str());
    texts.filter(|text| text.contains(CONTINUE)).count()
}

/// Waits until it is told to go on for the `count`th time, and has it do so in `turn`.
async fn goes_on_in(conversation: &ScriptedConversation, count: usize, turn: &str) {
    until("the word to go on", || {
        times_told_to_go_on(conversation) == count
    })
    .await;
    takes(conversation, CONTINUE).await;
    conversation.lines([turn_start(turn), says(turn, "Where was I?")]);
}

/// In a third turn, `t3`: its program was gone in the two before.
async fn at_work_again() -> (Member, Running, ScriptedConversation) {
    let (member, run, conversation) = at_work().await;
    is_gone_in(&conversation, "t1");
    goes_on_in(&conversation, 1, "t2").await;
    is_gone_in(&conversation, "t2");
    goes_on_in(&conversation, 2, "t3").await;
    (member, run, conversation)
}

/// It goes on after a second each time. With a program that is gone in every turn that would never
/// end, and nobody sees what it uses up.
#[tokio::test]
async fn its_run_ends_once_its_program_was_gone_in_three_turns_in_a_row() {
    let (_member, run, conversation) = at_work().await;
    let goes_on_and_on = async {
        is_gone_in(&conversation, "t1");
        for count in 1..=5 {
            let turn = format!("t{}", count + 1);
            goes_on_in(&conversation, count, &turn).await;
            is_gone_in(&conversation, &turn);
        }
        times_told_to_go_on(&conversation)
    };
    let (end, _) = tokio::select! {
        ended = run.ended() => ended,
        times = goes_on_and_on => panic!("told to go on {times} times, and there is no end to it"),
    };
    let End::Transient { detail } = end else {
        panic!("{end:?}");
    };
    assert!(detail.contains("Antigravity"), "{detail}");
    assert_eq!(times_told_to_go_on(&conversation), 2);
}

#[tokio::test]
async fn a_turn_it_was_through_with_begins_the_count_of_its_lost_programs_anew() {
    let (_member, mut run, conversation) = at_work_again().await;
    conversation.line(turn_end("t3", "answer", ""));
    assert_eq!(run.turn_ended().await.as_deref(), Some("Where was I?"));
    let post = Message {
        from: CrewSpeaker::Member,
        ..message("m1", "The docs moved")
    };
    run.send(post, false).await;
    takes(&conversation, "The docs moved").await;
    conversation.line(turn_start("t4"));
    is_gone_in(&conversation, "t4");
    goes_on_in(&conversation, 3, "t5").await;
    is_gone_in(&conversation, "t5");
    goes_on_in(&conversation, 4, "t6").await;
    is_gone_in(&conversation, "t6");
    let (end, _) = run.ended().await;
    assert!(matches!(end, End::Transient { .. }), "{end:?}");
    assert_eq!(times_told_to_go_on(&conversation), 4);
}

/// The model had not begun yet. The next program has the message in the conversation's past, where
/// it tells of that turn's end: nobody else would have it go on.
#[tokio::test]
async fn it_goes_on_after_its_program_was_gone_before_a_word_was_heard() {
    let (_member, mut run, conversation) = at_work().await;
    conversation.as_past(|past| is_gone_in(past, "t1"));
    goes_on_in(&conversation, 1, "t2").await;
    conversation.line(turn_end("t2", "answer", ""));
    assert_eq!(run.turn_ended().await.as_deref(), Some("Where was I?"));
    run.input.send(Input::Stop).await.unwrap();
    assert_eq!(run.ended().await.0, End::Stopped);
}

#[tokio::test]
async fn programs_gone_before_a_word_was_heard_count_as_the_others_do() {
    let (_member, run, conversation) = at_work().await;
    conversation.as_past(|past| is_gone_in(past, "t1"));
    goes_on_in(&conversation, 1, "t2").await;
    is_gone_in(&conversation, "t2");
    until("the word to go on", || {
        times_told_to_go_on(&conversation) == 2
    })
    .await;
    takes(&conversation, CONTINUE).await;
    conversation.line(turn_start("t3"));
    conversation.as_past(|past| is_gone_in(past, "t3"));
    let (end, _) = run.ended().await;
    assert!(matches!(end, End::Transient { .. }), "{end:?}");
    assert_eq!(times_told_to_go_on(&conversation), 2);
}

/// While no program has the conversation nobody is told of a stop: it waits for whoever looks on,
/// as after one it is told of.
#[tokio::test]
async fn where_no_word_was_heard_it_waits_for_whoever_looks_on() {
    let (member, mut run, conversation) = at_work().await;
    let window = watched(&member, &mut run, &conversation).await;
    conversation.as_past(|past| is_gone_in(past, "t1"));
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(times_told_to_go_on(&conversation), 0);
    drop(window);
    goes_on_in(&conversation, 1, "t2").await;
    run.input.send(Input::Stop).await.unwrap();
    assert_eq!(run.ended().await.0, End::Stopped);
}

/// The crew stops the task, or pauses it, just as its program is gone.
#[tokio::test]
async fn nothing_has_it_go_on_that_is_to_stop() {
    for (is_pause, expected) in [(false, End::Stopped), (true, End::Paused)] {
        let (_member, run, conversation) = at_work().await;
        if is_pause {
            let deadline = Instant::now() + Duration::from_secs(600);
            run.input.send(Input::PauseSoon { deadline }).await.unwrap();
            until("an abort", || !conversation.sent("abort").is_empty()).await;
        }
        conversation.as_past(|past| is_gone_in(past, "t1"));
        if !is_pause {
            run.input.send(Input::Stop).await.unwrap();
        }
        assert_eq!(run.ended().await.0, expected);
        assert_eq!(times_told_to_go_on(&conversation), 0, "{is_pause}");
    }
}

/// Whoever it works for has it go on, whatever was before. A teammate's words do not.
#[tokio::test]
async fn words_of_those_it_works_for_begin_the_count_of_its_lost_programs_anew() {
    const WORDS: &str = "Use the other script";
    // One of them types into its window; what the others write comes in as a message.
    let sent = [CrewSpeaker::You, CrewSpeaker::Lead, CrewSpeaker::Member].map(Some);
    for from in [None].into_iter().chain(sent) {
        let (_member, run, conversation) = at_work_again().await;
        let row = if let Some(from) = from {
            let words = Message {
                from,
                ..message("m1", WORDS)
            };
            run.send(words, false).await;
            takes(&conversation, WORDS).await;
            fills(&conversation).pop().unwrap()["text"].clone()
        } else {
            conversation.line(user(WORDS));
            json!(WORDS)
        };
        conversation.line(event(json!({ "kind": "user_read", "text": row })));
        is_gone_in(&conversation, "t3");
        if from == Some(CrewSpeaker::Member) {
            let (end, _) = run.ended().await;
            assert!(matches!(end, End::Transient { .. }), "{end:?}");
            assert_eq!(times_told_to_go_on(&conversation), 2);
        } else {
            goes_on_in(&conversation, 3, "t4").await;
            run.input.send(Input::Stop).await.unwrap();
            assert_eq!(run.ended().await.0, End::Stopped, "{from:?}");
        }
    }
}

fn is_told_of_the_no(conversation: &ScriptedConversation) -> bool {
    let is_it = |fill: &Value| fill["text"].as_str() == Some(DENIED);
    fills(conversation).iter().any(is_it)
}

/// The engine ends a turn and hands over what waits in one step (`settle` in `cm-chat`'s
/// `agy/conversation`): the conversation is never seen idle between the two.
#[tokio::test]
async fn a_turn_that_followed_a_no_at_once_is_heard_as_it_ends() {
    let (_member, mut run, conversation) = at_work().await;
    conversation.notice(notice::TURN_STOPPED_BY_DENIAL, &[]);
    conversation.lines([
        turn_end("t1", "aborted", ""),
        user("And then rest"),
        turn_start("t2"),
    ]);
    tokio::time::sleep(Duration::from_secs(2)).await;
    conversation.lines([says("t2", "Rested."), turn_end("t2", "answer", "")]);
    assert_eq!(run.turn_ended().await.as_deref(), Some("Rested."));
    assert!(!is_told_of_the_no(&conversation));
    run.input.send(Input::Stop).await.unwrap();
    assert_eq!(run.ended().await.0, End::Stopped);
}

/// A no with a reason goes in as its next words by itself, and no notice comes with it: the turn
/// ends as one that was stopped, while whoever wrote the reason still looks on.
#[tokio::test]
async fn a_no_with_a_reason_is_all_it_hears_and_holds_nothing_up() {
    let (member, mut run, conversation) = at_work().await;
    let window = watched(&member, &mut run, &conversation).await;
    conversation.lines([
        turn_end("t1", "aborted", ""),
        user("Use the other script"),
        turn_start("t2"),
    ]);
    tokio::time::sleep(Duration::from_secs(2)).await;
    conversation.lines([says("t2", "Used it."), turn_end("t2", "answer", "")]);
    assert_eq!(run.turn_ended().await.as_deref(), Some("Used it."));
    assert!(!is_told_of_the_no(&conversation));
    drop(window);
    run.input.send(Input::Stop).await.unwrap();
    assert_eq!(run.ended().await.0, End::Stopped);
}

#[tokio::test]
async fn a_failed_turn_ends_it_by_what_the_notice_says() {
    let end = fails(&[
        (notice::KIND, notice::USAGE_LIMIT),
        (notice::GROUP, "gemini"),
        (notice::RESETS_AT, "2100-01-01T00:00:00Z"),
    ])
    .await;
    let End::Limit { until, detail } = end else {
        panic!("{end:?}");
    };
    assert_eq!(until, Some("2100-01-01T00:00:00Z".parse().unwrap()));
    assert!(detail.contains("Gemini"), "{detail}");
    for (kind, expected) in [
        (notice::SUSPENDED, CrewProblem::CannotStart),
        (notice::KEY_REFUSED, CrewProblem::SignedOut),
        (notice::SIGNED_OUT, CrewProblem::SignedOut),
    ] {
        let end = fails(&[(notice::KIND, kind), (notice::DETAIL, "No.")]).await;
        let End::Unavailable { problem, detail } = end else {
            panic!("{kind}: {end:?}");
        };
        assert_eq!(problem, expected, "{kind}");
        assert!(detail.contains("Antigravity"), "{detail}");
    }
    let end = fails(&[(notice::KIND, notice::KEPT_RETRYING)]).await;
    assert!(matches!(end, End::Exited { .. }), "{end:?}");
}

#[tokio::test]
async fn what_the_account_knows_against_it_keeps_it_from_starting() {
    let member = Member::new();
    let worker = TeamMemberRef::of(member.account, Provider::Antigravity);
    let known = ProviderProblem::Suspended {
        words: "No.".into(),
        appeal_page: None,
        at: Timestamp::now(),
    };
    member.world.agys.has(member.account, Some(known));
    let run = member.start(member.lab.spec(worker.clone(), fresh("Do it")));
    let (end, _) = run.ended().await;
    assert!(
        matches!(
            &end,
            End::Unavailable {
                problem: CrewProblem::CannotStart,
                ..
            }
        ),
        "{end:?}"
    );
    assert_eq!(member.world.agys.readied(), [], "nothing was asked for it");

    member.world.agys.has(member.account, None);
    let full = ApiError::new(ErrorCode::ChatLimitReached, "at most 2");
    member.world.agys.refuses(full);
    let run = member.start(member.lab.spec(worker, fresh("Do it")));
    assert_eq!(run.ended().await.0, End::ChatsFull);
    assert_eq!(member.runners.count(), 0);
}
