//! Pictures with what the person says to a goal: a new one, one that waits for a lead, one whose
//! lead starts up and one that runs. They stay with their message until Claude Code took it,
//! whatever becomes of the lead or the daemon meanwhile.

use std::time::Duration;

use cm_proto::chat::{ChatImageQuery, ChatRef};
use cm_proto::{CrewGoalState, method};

use crate::common::eventually;
use crate::support::{
    Crew, GOAL, LIMIT, PERSONAL_CARD, Setup, WORK_CARD, attached, entered, event, failed_end,
    filled, filled_with, free_for_picture, hello, images, not_saved, picture, pressed, settle,
    took, turn_end,
};

/// The pictures kept for the goal.
fn kept(crew: &Crew) -> usize {
    let folder = crew
        .daemon
        .paths
        .data_dir()
        .join("crew-leads-played")
        .join(format!("{GOAL}.pictures"));
    std::fs::read_dir(folder).map_or(0, |entries| entries.count())
}

/// The bytes of a conversation's image `id`, as the app shows it, base64.
async fn shown(crew: &Crew, chat: &ChatRef, id: &str) -> String {
    crew.cli
        .call::<method::ChatImageGet>(ChatImageQuery {
            chat: chat.clone(),
            image: id.into(),
            offset: 0,
        })
        .await
        .unwrap()
        .data
}

/// What a message with pictures looks like once Claude Code took it.
fn with_images(text: &str, count: usize) -> serde_json::Value {
    event(serde_json::json!({
        "kind": "user", "text": text, "origin": "composer", "images": count,
    }))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_goal_begins_with_pictures_and_no_words() {
    let crew = Crew::start(Setup::default()).await;
    crew.add_goal(GOAL);
    let pictures = [picture(1), picture(2)];
    crew.leads.start_with(GOAL, "", &pictures).await.unwrap();
    let goal = crew.goal(GOAL);
    let chat = goal.chat.unwrap();
    let work = crew.conversation(&chat).await;
    assert_eq!(kept(&crew), 2);
    work.lines(hello());
    let ids = attached(&work, 0, 2).await;
    assert_eq!(shown(&crew, &chat, &ids[1]).await, pictures[1]);
    pressed(&work, 1).await;
    work.lines([
        with_images("[Image #1][Image #2]", 2),
        event(serde_json::json!({ "kind": "turn_start", "turn": "t1" })),
    ]);
    eventually(|| async { kept(&crew) == 0 }).await;
    work.line(turn_end("t1"));
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn pictures_wait_with_their_message_for_a_lead_and_over_a_restart() {
    let crew = Crew::start(Setup::default()).await;
    for card in [WORK_CARD, PERSONAL_CARD] {
        crew.core.edit_card(card, |card| card.is_held = true);
    }
    crew.add_goal(GOAL);
    crew.leads
        .start_with(GOAL, "Fix this page", &[picture(1)])
        .await
        .unwrap();
    crew.until_waiting(GOAL).await;
    crew.leads
        .say_with(GOAL, "k1", "And this one", &[picture(2), picture(3)])
        .await
        .unwrap();
    let said = |crew: &Crew| -> Vec<(String, u32)> {
        let waiting = crew.goal(GOAL).waiting_messages.into_iter();
        waiting.map(|each| (each.key, each.images)).collect()
    };
    let both = [("first".to_owned(), 1), ("k1".to_owned(), 2)];
    assert_eq!(said(&crew), both);
    assert_eq!(kept(&crew), 3);
    let crew = crew.restarted().await;
    eventually(|| async { said(&crew) == both }).await;
    assert_eq!(kept(&crew), 3, "they outlive the daemon");
    crew.core.edit_card(WORK_CARD, |card| card.is_held = false);
    crew.leads.recheck();
    let chat = crew.until_on(GOAL, crew.work).await.chat.unwrap();
    let work = crew.conversation(&chat).await;
    work.lines(hello());
    attached(&work, 0, 1).await;
    entered(&work, "Fix this page").await;
    work.lines([
        with_images("[Image #1] Fix this page", 1),
        event(serde_json::json!({ "kind": "turn_start", "turn": "t1" })),
    ]);
    let ids = attached(&work, 1, 2).await;
    assert_eq!(shown(&crew, &chat, &ids[0]).await, picture(2));
    entered(&work, "And this one").await;
    work.lines([
        with_images("[Image #1][Image #2] And this one", 2),
        event(serde_json::json!({ "kind": "user_read", "text": "And this one" })),
        turn_end("t1"),
    ]);
    eventually(|| async { kept(&crew) == 0 }).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn pictures_go_along_to_the_next_lead() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.mid_turn(GOAL).await;
    crew.record(goal.session.as_deref().unwrap());
    crew.leads
        .say_with(GOAL, "k1", "Like this", &[picture(9)])
        .await
        .unwrap();
    // On its way in as Work's limit ends the turn.
    images(&work, 1).await;
    work.line(failed_end("t1", LIMIT));
    let moved = crew.until_on(GOAL, crew.personal).await;
    assert_eq!(kept(&crew), 1);
    let chat = moved.chat.unwrap();
    let personal = crew.conversation(&chat).await;
    personal.lines(hello());
    let line = entered(&personal, "[Pilot handed over from 駕駛員").await;
    personal.lines(took("t2", &line));
    let ids = attached(&personal, 0, 1).await;
    assert_eq!(shown(&crew, &chat, &ids[0]).await, picture(9));
    entered(&personal, "Like this").await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_key_is_one_message_whatever_its_pictures() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    for _ in 0..2 {
        crew.leads
            .say_with(GOAL, "k1", "Like this", &[picture(9)])
            .await
            .unwrap();
    }
    assert_eq!(kept(&crew), 1);
    attached(&work, 0, 1).await;
    entered(&work, "Like this").await;
    settle().await;
    assert_eq!(work.saved_images().len(), 1);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn words_go_without_pictures_that_do_not_attach_and_say_so() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.answered(GOAL).await;
    settle().await;
    crew.leads
        .say_with(GOAL, "k1", "Like this", &[picture(9)])
        .await
        .unwrap();
    let began = std::time::Instant::now();
    let mut failed = 0;
    // Tried again for a while.
    while filled(&work).len() < 2 && began.elapsed() < Duration::from_secs(40) {
        if work.saved_images().len() > failed {
            not_saved(&work, failed).await;
            failed += 1;
        } else {
            free_for_picture(&work);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(failed > 1, "{failed}");
    let fill = filled_with(&work, "Like this").await;
    assert!(
        fill["text"]
            .as_str()
            .unwrap()
            .contains("[A picture that came with this could not be attached.]"),
        "{fill}"
    );
    eventually(|| async { kept(&crew) == 0 }).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_no_picture_or_nothing_at_all_is_refused() {
    let crew = Crew::start(Setup::default()).await;
    crew.answered(GOAL).await;
    let not = ["aGVsbG8=".to_owned()];
    assert!(crew.leads.say_with(GOAL, "k1", "x", &not).await.is_err());
    assert!(crew.leads.say(GOAL, "k2", "").await.is_err());
    assert_eq!(kept(&crew), 0);
    crew.leads.end(GOAL).await;
    assert_ne!(crew.goal(GOAL).state, CrewGoalState::Waiting);
    crew.stop().await;
}
