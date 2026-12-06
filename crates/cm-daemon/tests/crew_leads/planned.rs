//! A switch planned ahead: a lead whose account used 90 % of a usage window writes a handover
//! note and hands the goal to another lead card before the limit, never while something is
//! merged; with no other lead card the person is only told, once.

use std::time::Duration;

use cm_proto::{TeamHandoverCause, TeamQuotaWindow};

use crate::support::{
    Crew, GOAL, Setup, entered, filled, hello, said, settle, took, turn_end, until_closed,
};

const ASK: &str = "reply with a short handover note";
const NOTE: &str = "The login form is half done; ask the user about Safari before the tests.";
const PAGE: &str = "Tasks at work:\n- t0001 “Login form” (Codex): working";

#[tokio::test(flavor = "multi_thread")]
async fn a_lead_nearly_out_of_usage_writes_a_note_and_hands_over_ahead() {
    let crew = Crew::start(Setup {
        is_personal_synced: false,
        ..Setup::default()
    })
    .await;
    crew.leads.time_notes(Duration::from_secs(60));
    crew.core.set_page(PAGE);
    let (goal, work) = crew.answered(GOAL).await;
    crew.record(goal.session.as_deref().unwrap());

    crew.core
        .set_usage(crew.work, &[(TeamQuotaWindow::FiveHour, 92)]);
    let ask = entered(&work, ASK).await;
    assert!(
        ask.contains("92% of its 5-hour usage") && ask.contains("監工 2 takes this goal over"),
        "{ask}"
    );
    let (_, planned) = crew.leads.handover(GOAL).await;
    let planned = planned.unwrap();
    assert_eq!(planned.cause, TeamHandoverCause::NearlyFull);
    assert_eq!(planned.to.as_deref(), Some("監工 2"));
    assert!(planned.is_asked);
    assert_eq!(
        crew.leads.leading(crew.work),
        [GOAL],
        "it stays until it wrote"
    );

    work.lines(took("t2", &ask));
    work.line(said("t2", NOTE));
    work.line(turn_end("t2"));
    let moved = crew.until_on(GOAL, crew.personal).await;
    until_closed(&work).await;
    let change = moved.lead_changes.last().unwrap();
    assert_eq!(change.cause, Some(TeamHandoverCause::NearlyFull));
    assert!(change.context_lost);
    let (notes, planned) = crew.leads.handover(GOAL).await;
    assert_eq!(planned, None);
    assert_eq!(notes.len(), 1);
    assert_eq!(
        (notes[0].text.as_str(), notes[0].by.as_str()),
        (NOTE, "監工")
    );

    let personal = crew.conversation(moved.chat.as_ref().unwrap()).await;
    personal.lines(hello());
    crew.leads.say(GOAL, "k1", "How far is it?").await.unwrap();
    let brief = entered(&personal, "[Lead handed over from 監工").await;
    for words in [
        "監工 had nearly used up its usage",
        "The note 監工 wrote for you at ",
        NOTE,
        "Where the goal stands, as Claude Manager keeps it:\nTasks at work:",
        "then tell the user briefly where the goal stands.",
    ] {
        assert!(brief.contains(words), "{words}: {brief}");
    }
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn without_another_lead_card_the_person_is_only_told_once() {
    let crew = Crew::start(Setup {
        has_personal: false,
        ..Setup::default()
    })
    .await;
    let (_, work) = crew.answered(GOAL).await;
    crew.core
        .set_usage(crew.work, &[(TeamQuotaWindow::Weekly, 93)]);
    tokio::time::timeout(crate::common::WAIT, async {
        while crew.core.alone().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the person is told");
    // Cards looked at again change nothing.
    crew.leads.recheck();
    settle().await;
    assert_eq!(
        crew.core.alone(),
        [(GOAL.to_owned(), crew.work, TeamQuotaWindow::Weekly)]
    );
    assert!(
        filled(&work).iter().all(|text| !text.contains(ASK)),
        "nobody to hand over to, so no note is asked for"
    );
    assert!(!work.is_closed());
    assert_eq!(crew.leads.leading(crew.work), [GOAL]);
    assert_eq!(crew.leads.handover(GOAL).await.1, None);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lead_busy_past_the_time_hands_over_without_a_note_but_never_mid_merge() {
    let crew = Crew::start(Setup {
        is_personal_synced: false,
        ..Setup::default()
    })
    .await;
    crew.leads.time_notes(Duration::from_millis(300));
    let (goal, work) = crew.mid_turn(GOAL).await;
    crew.record(goal.session.as_deref().unwrap());
    crew.core.set_merging(true);
    crew.core
        .set_usage(crew.work, &[(TeamQuotaWindow::FiveHour, 95)]);
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert!(!work.is_closed(), "the turn under way ends first");

    work.line(turn_end("t1"));
    settle().await;
    settle().await;
    assert!(!work.is_closed(), "a task of the goal is being merged");
    assert!(
        filled(&work).iter().all(|text| !text.contains(ASK)),
        "past its time no note is asked for"
    );
    crew.core.set_merging(false);
    let moved = crew.until_on(GOAL, crew.personal).await;
    assert_eq!(
        moved.lead_changes.last().unwrap().cause,
        Some(TeamHandoverCause::NearlyFull)
    );
    assert!(crew.leads.handover(GOAL).await.0.is_empty(), "no note");
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_window_that_resets_before_the_switch_keeps_the_lead() {
    let crew = Crew::start(Setup::default()).await;
    crew.leads.time_notes(Duration::from_secs(60));
    let (_, work) = crew.answered(GOAL).await;
    crew.core
        .set_usage(crew.work, &[(TeamQuotaWindow::FiveHour, 91)]);
    let ask = entered(&work, ASK).await;
    crew.core
        .set_usage(crew.work, &[(TeamQuotaWindow::FiveHour, 4)]);
    tokio::time::timeout(crate::common::WAIT, async {
        while crew.leads.handover(GOAL).await.1.is_some() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the plan ends");
    work.lines(took("t2", &ask));
    work.line(said("t2", NOTE));
    work.line(turn_end("t2"));
    settle().await;
    assert!(!work.is_closed());
    assert_eq!(crew.leads.leading(crew.work), [GOAL]);
    crew.stop().await;
}
