//! A goal that changes leads: the same session on the next lead with conversation sync, a new
//! conversation from a brief without it, and what goes along.

use cm_proto::TeamHandoverCause;

use crate::support::{
    Crew, GOAL, LIMIT, PERSONAL_CARD, Setup, WORK_CARD, answered, entered, failed, failed_end,
    filled, filled_with, hello, read, send, settle, took, turn_end, user,
};

#[tokio::test(flavor = "multi_thread")]
async fn a_usage_limit_moves_the_same_session_to_the_next_lead() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.answered(GOAL).await;
    let chat = goal.chat.unwrap();
    crew.record(&chat.session);
    work.lines(failed("t2", "How far is it?", LIMIT));
    let moved = crew.until_on(GOAL, crew.personal).await;
    assert_eq!(
        moved.session.as_deref(),
        Some(chat.session.as_str()),
        "the same conversation goes on"
    );
    assert_eq!(moved.lead, Some(crew.personal));
    let change = moved.lead_changes.last().unwrap();
    assert_eq!(change.from.as_ref().unwrap().name, "Work");
    assert_eq!(change.to.name, "Personal");
    assert_eq!(change.cause, Some(TeamHandoverCause::FiveHourLimit));
    assert!(!change.context_lost);
    assert!(work.is_closed(), "Work's Claude Code ended");
    assert!(
        !crew.core.is_granted(&work.lead_server().unwrap()),
        "and gave its tools back"
    );
    assert_eq!(
        crew.core.observed(),
        [(crew.work, false)],
        "the workers' view hears of the limit"
    );
    assert_eq!(crew.leads.leading(crew.work), Vec::<String>::new());
    assert_eq!(crew.leads.leading(crew.personal), [GOAL]);
    let personal = crew.conversation(moved.chat.as_ref().unwrap()).await;
    let started = personal.started_with();
    assert_eq!(started["isResumed"], true);
    assert_eq!(started["session"], chat.session.as_str());
    personal.lines(cm_daemon::testing::ready_and_hello());
    entered(
        &personal,
        "[Pilot handed over from 駕駛員 to 駕駛員 2: 駕駛員 reached its usage limit] Continue where \
         you left off.",
    )
    .await;
    crew.stop().await;
}

/// Usage credits, an API balance, a quota: no window's limit, so none is named.
#[tokio::test(flavor = "multi_thread")]
async fn a_lead_out_of_credits_hands_over_naming_no_window() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.answered(GOAL).await;
    crew.record(goal.session.as_deref().unwrap());
    let out = "You're out of usage credits. /model to switch models.";
    work.lines(failed("t2", "How far is it?", out));
    let moved = crew.until_on(GOAL, crew.personal).await;
    let change = moved.lead_changes.last().unwrap();
    assert_eq!(change.cause, Some(TeamHandoverCause::UsageLimit));
    assert_eq!(moved.session, goal.session, "the same conversation goes on");
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn without_sync_the_next_lead_starts_over_from_a_brief() {
    let crew = Crew::start(Setup {
        is_personal_synced: false,
        ..Setup::default()
    })
    .await;
    let (goal, work) = crew.answered(GOAL).await;
    let chat = goal.chat.unwrap();
    crew.record(&chat.session);
    work.lines(failed("t2", "Go on", LIMIT));
    let moved = crew.until_on(GOAL, crew.personal).await;
    let session = moved.session.clone().unwrap();
    assert_ne!(session, chat.session, "a new conversation");
    let change = moved.lead_changes.last().unwrap();
    assert!(change.context_lost);
    assert_eq!(change.cause, Some(TeamHandoverCause::FiveHourLimit));
    let personal = crew.conversation(moved.chat.as_ref().unwrap()).await;
    assert_eq!(personal.started_with()["isResumed"], false);
    personal.lines(hello());
    let brief = entered(&personal, "[Pilot handed over from 駕駛員").await;
    assert!(
        brief.contains("its conversation could not come along"),
        "{brief}"
    );
    assert!(brief.contains("Goal: Fix the login page"), "{brief}");
    // The conversation before stays the goal's: no account lists it.
    for account in [crew.work, crew.personal] {
        let listed = crate::hidden::listed(&crew, account).await;
        assert!(!listed.contains(&chat.session), "{listed:?}");
    }
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_record_the_library_does_not_hold_starts_over_from_a_brief() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.answered(GOAL).await;
    // Both sync, but the conversation's record never reached this computer's library.
    work.lines(failed("t2", "Go on", LIMIT));
    let moved = crew.until_on(GOAL, crew.personal).await;
    assert_ne!(
        moved.session, goal.session,
        "not an empty conversation under the old id"
    );
    assert!(moved.lead_changes.last().unwrap().context_lost);
    // The brief never goes in before Personal stops: it starts again under the same id.
    let personal = crew.conversation(moved.chat.as_ref().unwrap()).await;
    personal.account_stopping();
    crew.until_idle(GOAL).await;
    crew.leads.open(GOAL).await.unwrap();
    let again = crew.goal(GOAL);
    assert_eq!(again.session, moved.session);
    let again = crew.conversation(again.chat.as_ref().unwrap()).await;
    assert_eq!(again.started_with()["isResumed"], false);
    again.lines(hello());
    entered(&again, "could not come along").await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lead_whose_card_goes_or_is_held_hands_the_conversation_on_after_its_turn() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.mid_turn(GOAL).await;
    crew.record(goal.session.as_deref().unwrap());
    crew.core.edit_card(WORK_CARD, |card| card.is_held = true);
    crew.leads.recheck();
    settle().await;
    assert!(!work.is_closed(), "the turn goes on");
    work.line(turn_end("t1"));
    let moved = crew.until_on(GOAL, crew.personal).await;
    assert_eq!(moved.session, goal.session);
    assert_eq!(
        moved.lead_changes.last().unwrap().cause,
        Some(TeamHandoverCause::MemberHeld)
    );
    assert!(work.is_closed());
    // Held no more, it takes over once Personal's card goes, between turns at once.
    crew.core.edit_card(WORK_CARD, |card| card.is_held = false);
    let personal = crew.conversation(moved.chat.as_ref().unwrap()).await;
    personal.lines(hello());
    crew.until_running(GOAL).await;
    crew.core.remove_card(PERSONAL_CARD);
    crew.leads.recheck();
    let back = crew.until_on(GOAL, crew.work).await;
    assert_eq!(
        back.lead_changes.last().unwrap().cause,
        Some(TeamHandoverCause::MemberRemoved)
    );
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hold_taken_off_before_the_turn_ends_leaves_the_goal_where_it_is() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    crew.core.edit_card(WORK_CARD, |card| card.is_held = true);
    crew.leads.recheck();
    settle().await;
    crew.core.edit_card(WORK_CARD, |card| card.is_held = false);
    crew.leads.recheck();
    settle().await;
    work.line(turn_end("t1"));
    settle().await;
    assert!(!work.is_closed());
    assert_eq!(crew.leads.leading(crew.work), [GOAL]);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_claude_did_not_read_goes_along() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.mid_turn(GOAL).await;
    let chat = goal.chat.unwrap();
    crew.record(&chat.session);
    send(&crew, &chat, "q1", "Also check Safari").await;
    entered(&work, "Also check Safari").await;
    work.line(user("Also check Safari"));
    work.line(failed_end("t1", LIMIT));
    let moved = crew.until_on(GOAL, crew.personal).await;
    let personal = crew.conversation(moved.chat.as_ref().unwrap()).await;
    personal.lines(hello());
    let line = entered(&personal, "[Pilot handed over from 駕駛員").await;
    personal.lines(took("t2", &line));
    // With the line when both waited as it got going, else during its turn.
    if !line.contains("Also check Safari") {
        entered(&personal, "Also check Safari").await;
        personal.line(read("Also check Safari"));
    }
    settle().await;
    let gone_in: Vec<String> = filled(&personal)
        .into_iter()
        .filter(|text| text.contains("Also check Safari"))
        .collect();
    assert_eq!(gone_in.len(), 1, "once: {gone_in:?}");
    crew.stop().await;
}

/// The message Claude Code took as its prompt and answered with the limit: the next lead reads
/// it in the conversation, or gets it again where that cannot come along.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_the_limit_answered_is_not_lost_with_the_conversation() {
    let crew = Crew::start(Setup {
        is_personal_synced: false,
        ..Setup::default()
    })
    .await;
    let (_, work) = crew.answered(GOAL).await;
    work.lines(failed("t2", "And what about Safari?", LIMIT));
    let moved = crew.until_on(GOAL, crew.personal).await;
    assert!(moved.lead_changes.last().unwrap().context_lost);
    let personal = crew.conversation(moved.chat.as_ref().unwrap()).await;
    personal.lines(hello());
    let brief = entered(&personal, "could not come along").await;
    personal.lines(took("t1", &brief));
    if !brief.contains("And what about Safari?") {
        entered(&personal, "And what about Safari?").await;
    }
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_handover_line_waits_until_claude_code_took_it() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.mid_turn(GOAL).await;
    crew.record(goal.session.as_deref().unwrap());
    work.line(failed_end("t1", LIMIT));
    let moved = crew.until_on(GOAL, crew.personal).await;
    let personal = crew.conversation(moved.chat.as_ref().unwrap()).await;
    personal.lines(hello());
    // The line goes into the box, but Personal stops before Claude Code took it.
    filled_with(&personal, "[Pilot handed over").await;
    personal.account_stopping();
    let idle = crew.until_idle(GOAL).await;
    assert_eq!(idle.lead, Some(crew.personal));
    crew.leads.open(GOAL).await.unwrap();
    let opened = crew.goal(GOAL);
    let again = crew.conversation(opened.chat.as_ref().unwrap()).await;
    again.lines(hello());
    let line = entered(&again, "[Pilot handed over from 駕駛員 to 駕駛員 2").await;
    assert!(
        line.trim_end().ends_with("Continue where you left off."),
        "{line}"
    );
    again.lines(answered("t2", &line, "Going on."));
    crew.stop().await;
}
