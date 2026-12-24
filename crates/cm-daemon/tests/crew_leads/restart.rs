//! A daemon that stops and starts again: a goal that ran is idle on its lead and stays hidden,
//! one that waited for a lead waits again and goes on from where it was, with what waited.

use cm_daemon::testing::FakeCore;
use cm_proto::{CrewGoalState, CrewGoalWaitReason};

use crate::support::{
    Crew, GOAL, LIMIT, OTHER, PERSONAL_CARD, Setup, WORK_CARD, entered, failed_end, hello, settle,
    until_closed,
};
use crate::waiting::{only_the_other_goes_on, stop_waiting};

#[tokio::test(flavor = "multi_thread")]
async fn a_goal_that_ran_is_idle_on_its_lead_and_hidden() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, _work) = crew.mid_turn(GOAL).await;
    let session = goal.session.clone().unwrap();
    crew.record(&session);
    let crew = crew.restarted().await;
    let idle = crew.until_idle(GOAL).await;
    assert_eq!(idle.lead, Some(crew.work));
    assert!(idle.chat.is_none() && idle.lead_changes.is_empty());
    assert!(
        !crate::hidden::listed(&crew, crew.work)
            .await
            .contains(&session)
    );
    crew.leads.open(GOAL).await.unwrap();
    let opened = crew.goal(GOAL);
    let again = crew.conversation(opened.chat.as_ref().unwrap()).await;
    assert_eq!(again.started_with()["isResumed"], true);
    assert_eq!(opened.session.as_deref(), Some(session.as_str()));
    crew.stop().await;
}

/// The daemon is gone without a word: the goal still says that it runs.
#[tokio::test(flavor = "multi_thread")]
async fn a_goal_a_daemon_left_running_is_told_idle() {
    let crew = Crew::start(Setup::default()).await;
    crew.mid_turn(GOAL).await;
    let core = crew.core.clone();
    let crew = crew.restarted().await;
    crew.until_idle(GOAL).await;
    // As if the stop had not been told, and the run's mark was left behind.
    core.edit_goal(GOAL, |goal| goal.state = CrewGoalState::Running);
    let folder = crew.daemon.paths.data_dir().join("crew-leads-played");
    std::fs::write(
        folder.join(format!("{GOAL}.next")),
        r#"{"stood":"running"}"#,
    )
    .unwrap();
    let crew = crew.restarted().await;
    crew.until_idle(GOAL).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_first_message_that_waited_for_a_lead_goes_in_after_the_restart() {
    let crew = Crew::start(Setup::default()).await;
    for card in [WORK_CARD, crate::support::PERSONAL_CARD] {
        crew.core.edit_card(card, |card| card.is_held = true);
    }
    crew.start_goal(GOAL, "Fix the login page").await;
    crew.until_waiting(GOAL).await;
    let mode = {
        use std::os::unix::fs::PermissionsExt;
        let file = crew
            .daemon
            .paths
            .data_dir()
            .join("crew-leads-played")
            .join(format!("{GOAL}.txt"));
        std::fs::metadata(file).unwrap().permissions().mode() & 0o777
    };
    assert_eq!(mode, 0o600, "only the user's");
    let crew = crew.restarted().await;
    crew.core.edit_card(WORK_CARD, |card| card.is_held = false);
    crew.leads.recheck();
    let goal = crew.until_on(GOAL, crew.work).await;
    let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
    work.lines(hello());
    entered(&work, "Fix the login page").await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_of_leads_that_waited_goes_on_after_the_restart() {
    let crew = Crew::start(Setup {
        has_personal: false,
        ..Setup::default()
    })
    .await;
    let (goal, work) = crew.mid_turn(GOAL).await;
    crew.record(goal.session.as_deref().unwrap());
    work.line(failed_end("t1", LIMIT));
    let waiting = crew.until_waiting(GOAL).await;
    assert_eq!(waiting.waiting.unwrap().reason, CrewGoalWaitReason::Resting);
    let crew = crew.restarted().await;
    let mut cards = vec![crate::support::card(
        WORK_CARD,
        "駕駛員",
        crew.work,
        "Work",
        2,
    )];
    cards[0].is_held = true;
    cards.push(crate::support::card(
        crate::support::PERSONAL_CARD,
        "駕駛員 2",
        crew.personal,
        "Personal",
        2,
    ));
    crew.core.set_project(cards, vec![crew.folder()]);
    crew.leads.recheck();
    let moved = crew.until_on(GOAL, crew.personal).await;
    assert_eq!(moved.session, goal.session);
    let personal = crew.conversation(moved.chat.as_ref().unwrap()).await;
    personal.lines(hello());
    entered(&personal, "[Pilot handed over from 駕駛員 to 駕駛員 2").await;
    settle().await;
    crew.stop().await;
}

/// Nothing starts, neither its account nor its conversation, and what waited for it stays.
#[tokio::test(flavor = "multi_thread")]
async fn a_goal_the_person_stopped_while_it_waited_stays_stopped_after_the_restart() {
    let crew = Crew::start(Setup::default()).await;
    let cards = [WORK_CARD, PERSONAL_CARD];
    let hold = |core: &FakeCore, is_held| {
        for id in cards {
            core.edit_card(id, |card| card.is_held = is_held);
        }
    };
    let (goal, work) = crew.answered(GOAL).await;
    crew.record(goal.session.as_deref().unwrap());
    hold(&crew.core, true);
    crew.leads.recheck();
    until_closed(&work).await;
    crew.until_waiting(GOAL).await;
    crew.leads.say(GOAL, "k1", "Where are we?").await.unwrap();
    crew.start_goal(OTHER, "Fix the tests").await;
    crew.until_waiting(OTHER).await;
    stop_waiting(&crew).await;

    // As if the earlier daemon had left without a word.
    crew.core
        .edit_goal(GOAL, |goal| goal.state = CrewGoalState::Running);
    let crew = crew.restarted().await;
    crew.until_waiting(GOAL).await;
    hold(&crew.core, false);
    only_the_other_goes_on(&crew, crew.work).await;

    crew.leads.open(GOAL).await.unwrap();
    let moved = crew.until_on(GOAL, crew.personal).await;
    assert_eq!(moved.session, goal.session);
    let personal = crew.conversation(moved.chat.as_ref().unwrap()).await;
    personal.lines(hello());
    entered(&personal, "Where are we?").await;
    crew.stop().await;
}

/// The store could not be read: an empty list of goals lets go of nothing they kept.
#[tokio::test(flavor = "multi_thread")]
async fn goals_that_could_not_be_read_keep_what_waits_for_them() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, _work) = crew.mid_turn(GOAL).await;
    let session = goal.session.unwrap();
    crew.record(&session);
    for card in [WORK_CARD, crate::support::PERSONAL_CARD] {
        crew.core.edit_card(card, |card| card.is_held = true);
    }
    crew.start_goal(crate::support::OTHER, "Fix the tests")
        .await;
    crew.until_waiting(crate::support::OTHER).await;
    crew.core.set_unreadable(true);
    let crew = crew.restarted().await;
    settle().await;
    assert!(
        !crate::hidden::listed(&crew, crew.work)
            .await
            .contains(&session),
        "its conversation stays hidden"
    );
    crew.core.set_unreadable(false);
    let crew = crew.restarted().await;
    crew.core.edit_card(WORK_CARD, |card| card.is_held = false);
    crew.leads.recheck();
    let other = crew.until_on(crate::support::OTHER, crew.work).await;
    let work = crew.conversation(other.chat.as_ref().unwrap()).await;
    work.lines(hello());
    entered(&work, "Fix the tests").await;
    crew.stop().await;
}
