//! A switch planned ahead: a lead whose account used 90 % of a usage window writes a handover
//! note and hands the goal to another lead card before the limit, only while nothing is under
//! way, never while something is merged, and with what the person said meanwhile but not what
//! the lead answered, also when a turn is seen over before its end comes in, and with the note
//! also when a limit comes first; with no other lead card, or none left with a seat, the person
//! is only told, once. The note answers nobody: what a turn cut short or the note itself left is
//! gone on with after it, by whoever leads the goal then, unless the person stopped it.

use std::time::Duration;

use cm_daemon::testing::ScriptedConversation;
use cm_proto::{TeamHandoverCause, TeamQuotaWindow};
use serde_json::json;

use crate::again::{CONTINUE, DONE, GOES_ON, PASSING, count, next_lead, next_lead_waits, times};
use crate::common::eventually;
use crate::support::{
    Crew, GOAL, LIMIT, OTHER, PERSONAL_CARD, Setup, answered, entered, event, failed, failed_end,
    filled, filled_with, filling, hello, pressed, read, said, send, settle, took, turn_end,
    until_closed, user,
};

const ASK: &str = "reply with a short handover note";
const NOTE: &str = "The login form is half done; ask the user about Safari before the tests.";
const PAGE: &str = "Tasks at work:\n- t0001 “Login form” (Codex): working";
const WORDS: &str = "And check Safari as well, please.";
const MORE: &str = "Then the sign-up form.";
const STAYS: &str = "[Pilot taken up again: 駕駛員 had nearly used up its usage earlier] Continue \
                     where you left off.";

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
        ask.contains("92% of its 5-hour usage") && ask.contains("駕駛員 2 takes this goal over"),
        "{ask}"
    );
    let (_, planned) = crew.leads.handover(GOAL).await;
    let planned = planned.unwrap();
    assert_eq!(planned.cause, TeamHandoverCause::NearlyFull);
    assert_eq!(planned.to.as_deref(), Some("駕駛員 2"));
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
        (NOTE, "駕駛員")
    );

    let personal = crew.conversation(moved.chat.as_ref().unwrap()).await;
    personal.lines(hello());
    crew.leads.say(GOAL, "k1", "How far is it?").await.unwrap();
    let brief = entered(&personal, "[Pilot handed over from 駕駛員").await;
    for words in [
        "駕駛員 had nearly used up its usage",
        "The note 駕駛員 wrote for you at ",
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
    work.lines(took("t2", &ask));
    work.line(said("t2", NOTE));
    work.line(turn_end("t2"));
    until_called_off(&crew).await;
    settle().await;
    assert!(!work.is_closed());
    assert_eq!(times(&work), 0, "nothing is left to go on with");
    assert_eq!(crew.leads.leading(crew.work), [GOAL]);
    crew.stop().await;
}

/// The planned switch is off.
async fn until_called_off(crew: &Crew) {
    tokio::time::timeout(crate::common::WAIT, async {
        while crew.leads.handover(GOAL).await.1.is_some() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the plan ends");
}

/// The planned switch, once the lead's account is nearly full.
async fn until_planned(crew: &Crew) {
    tokio::time::timeout(crate::common::WAIT, async {
        while crew.leads.handover(GOAL).await.1.is_none() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("a switch is planned");
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_person_says_while_the_note_is_written_goes_along() {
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
    work.lines(took("t2", &ask));
    // Read in the note's turn, which puts it off.
    send(&crew, goal.chat.as_ref().unwrap(), "q1", WORDS).await;
    entered(&work, WORDS).await;
    work.lines([user(WORDS), read(WORDS)]);
    work.line(said("t2", NOTE));
    work.line(turn_end("t2"));

    let moved = crew.until_on(GOAL, crew.personal).await;
    until_closed(&work).await;
    let personal = crew.conversation(moved.chat.as_ref().unwrap()).await;
    personal.lines(hello());
    // Nobody needs to speak again: the brief goes in at once, and the words with it or after.
    let brief = entered(&personal, "[Pilot handed over from 駕駛員").await;
    assert!(brief.contains(NOTE), "{brief}");
    if !brief.contains(WORDS) {
        personal.lines(answered("t1", &brief, "On it."));
        entered(&personal, WORDS).await;
    }
    settle().await;
    assert_eq!(count(&personal, WORDS), 1, "{:?}", filled(&personal));
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn words_that_come_as_the_note_ends_get_their_turn_before_the_lead_goes() {
    let crew = Crew::start(Setup {
        is_personal_synced: false,
        ..Setup::default()
    })
    .await;
    crew.leads.time_notes(Duration::from_secs(60));
    let (goal, work) = crew.answered(GOAL).await;
    crew.record(goal.session.as_deref().unwrap());
    crew.core
        .set_usage(crew.work, &[(TeamQuotaWindow::FiveHour, 92)]);
    let ask = entered(&work, ASK).await;
    work.lines(took("t2", &ask));
    work.line(said("t2", NOTE));
    // Not read in the note's turn: Claude Code takes it as the next one right away.
    send(&crew, goal.chat.as_ref().unwrap(), "q1", WORDS).await;
    entered(&work, WORDS).await;
    let mut lines = vec![turn_end("t2")];
    lines.extend(took("t3", WORDS));
    work.lines(lines);
    settle().await;
    settle().await;
    assert!(!work.is_closed(), "their turn goes on");
    work.line(said("t3", "Safari works as well."));
    work.line(turn_end("t3"));

    let moved = crew.until_on(GOAL, crew.personal).await;
    until_closed(&work).await;
    assert_eq!(
        moved.lead_changes.last().unwrap().cause,
        Some(TeamHandoverCause::NearlyFull)
    );
    assert_eq!(crew.leads.handover(GOAL).await.0[0].text, NOTE);
    // Answered by the lead before, they are not said again.
    let personal = crew.conversation(moved.chat.as_ref().unwrap()).await;
    personal.lines(hello());
    crew.leads.say(GOAL, "k2", "How far is it?").await.unwrap();
    entered(&personal, "[Pilot handed over from 駕駛員").await;
    settle().await;
    assert!(
        filled(&personal).iter().all(|text| !text.contains(WORDS)),
        "{:?}",
        filled(&personal)
    );
    crew.stop().await;
}

/// Until the person's words were read once more than `spoken` times.
async fn until_read(crew: &Crew, spoken: usize) {
    tokio::time::timeout(crate::common::WAIT, async {
        while crew.core.spoke().len() <= spoken {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the person's words are read");
}

/// The lead wrote its note, and the person's words that came meanwhile are read in a turn of
/// their own, under way.
async fn words_after_the_note(crew: &Crew) -> ScriptedConversation {
    crew.leads.time_notes(Duration::from_secs(60));
    let (goal, work) = crew.answered(GOAL).await;
    crew.record(goal.session.as_deref().unwrap());
    crew.core
        .set_usage(crew.work, &[(TeamQuotaWindow::FiveHour, 92)]);
    let ask = entered(&work, ASK).await;
    work.lines(took("t2", &ask));
    work.line(said("t2", NOTE));
    send(crew, goal.chat.as_ref().unwrap(), "q1", WORDS).await;
    entered(&work, WORDS).await;
    let spoken = crew.core.spoke().len();
    let mut lines = vec![turn_end("t2")];
    lines.extend(took("t3", WORDS));
    work.lines(lines);
    until_read(crew, spoken).await;
    work
}

/// The daemon's runner tells where the conversation stands before the events that led there:
/// the turn is seen over before its end comes in.
#[tokio::test(flavor = "multi_thread")]
async fn words_answered_in_the_last_turn_stay_behind_though_its_end_comes_late() {
    let crew = Crew::start(Setup {
        is_personal_synced: false,
        ..Setup::default()
    })
    .await;
    let work = words_after_the_note(&crew).await;
    work.line(said("t3", "Safari works as well."));
    work.status_first();
    work.line(turn_end("t3"));

    let moved = crew.until_on(GOAL, crew.personal).await;
    until_closed(&work).await;
    assert_eq!(
        moved.lead_changes.last().unwrap().cause,
        Some(TeamHandoverCause::NearlyFull)
    );
    let personal = crew.conversation(moved.chat.as_ref().unwrap()).await;
    personal.lines(hello());
    crew.leads.say(GOAL, "k2", "How far is it?").await.unwrap();
    let brief = entered(&personal, "[Pilot handed over from 駕駛員").await;
    assert!(brief.contains(NOTE), "{brief}");
    // Words carried along go in before what the person said since.
    personal.lines(answered("t1", &brief, "On it."));
    filled_with(&personal, "How far is it?").await;
    assert!(
        filled(&personal).iter().all(|text| !text.contains(WORDS)),
        "{:?}",
        filled(&personal)
    );
    crew.stop().await;
}

/// Their turn ran into the usage limit before it answered them: they go along, and the limit is
/// why the goal moves, whichever comes in first.
#[tokio::test(flavor = "multi_thread")]
async fn words_a_turn_did_not_answer_go_along_though_its_end_comes_late() {
    let crew = Crew::start(Setup {
        is_personal_synced: false,
        ..Setup::default()
    })
    .await;
    let work = words_after_the_note(&crew).await;
    work.status_first();
    work.line(failed_end("t3", LIMIT));

    let moved = crew.until_on(GOAL, crew.personal).await;
    until_closed(&work).await;
    assert_eq!(
        moved.lead_changes.last().unwrap().cause,
        Some(TeamHandoverCause::FiveHourLimit)
    );
    assert_eq!(crew.core.observed(), [(crew.work, false)]);
    let personal = crew.conversation(moved.chat.as_ref().unwrap()).await;
    personal.lines(hello());
    let brief = entered(&personal, "[Pilot handed over from 駕駛員").await;
    if !brief.contains(WORDS) {
        personal.lines(answered("t1", &brief, "On it."));
        entered(&personal, WORDS).await;
    }
    crew.stop().await;
}

/// The person spoke while the lead wrote its note: their words go along with it, though the
/// note's turn is seen over before its end comes in.
#[tokio::test(flavor = "multi_thread")]
async fn words_the_note_put_off_go_along_though_its_end_comes_late() {
    let crew = Crew::start(Setup {
        is_personal_synced: false,
        ..Setup::default()
    })
    .await;
    crew.leads.time_notes(Duration::from_secs(60));
    let (goal, work) = crew.answered(GOAL).await;
    crew.record(goal.session.as_deref().unwrap());
    crew.core
        .set_usage(crew.work, &[(TeamQuotaWindow::FiveHour, 92)]);
    let ask = entered(&work, ASK).await;
    work.lines(took("t2", &ask));
    send(&crew, goal.chat.as_ref().unwrap(), "q1", WORDS).await;
    entered(&work, WORDS).await;
    let spoken = crew.core.spoke().len();
    work.lines([user(WORDS), read(WORDS)]);
    until_read(&crew, spoken).await;
    work.line(said("t2", NOTE));
    work.status_first();
    work.line(turn_end("t2"));

    let moved = crew.until_on(GOAL, crew.personal).await;
    until_closed(&work).await;
    let personal = crew.conversation(moved.chat.as_ref().unwrap()).await;
    personal.lines(hello());
    let brief = entered(&personal, "[Pilot handed over from 駕駛員").await;
    assert!(brief.contains(NOTE), "{brief}");
    if !brief.contains(WORDS) {
        personal.lines(answered("t1", &brief, "On it."));
        entered(&personal, WORDS).await;
    }
    crew.stop().await;
}

/// The lead wrote its note, and the turn after it ran into the usage limit before the goal could
/// move as planned: the note goes along all the same, and so do the words it put off.
#[tokio::test(flavor = "multi_thread")]
async fn a_written_note_goes_along_when_a_limit_comes_before_the_switch() {
    let crew = Crew::start(Setup {
        is_personal_synced: false,
        ..Setup::default()
    })
    .await;
    crew.leads.time_notes(Duration::from_secs(60));
    let (goal, work) = crew.answered(GOAL).await;
    let chat = goal.chat.as_ref().unwrap();
    crew.record(goal.session.as_deref().unwrap());
    crew.core
        .set_usage(crew.work, &[(TeamQuotaWindow::FiveHour, 92)]);
    let ask = entered(&work, ASK).await;
    work.lines(took("t2", &ask));
    // Read in the note's turn, which puts it off.
    send(&crew, chat, "q1", WORDS).await;
    entered(&work, WORDS).await;
    let spoken = crew.core.spoke().len();
    work.lines([user(WORDS), read(WORDS)]);
    until_read(&crew, spoken).await;
    work.line(said("t2", NOTE));
    // Taken as the next turn right away, which runs into the limit.
    send(&crew, chat, "q2", MORE).await;
    entered(&work, MORE).await;
    let spoken = crew.core.spoke().len();
    let mut lines = vec![turn_end("t2")];
    lines.extend(took("t3", MORE));
    work.lines(lines);
    until_read(&crew, spoken).await;
    work.line(failed_end("t3", LIMIT));

    let moved = crew.until_on(GOAL, crew.personal).await;
    until_closed(&work).await;
    assert_eq!(
        moved.lead_changes.last().unwrap().cause,
        Some(TeamHandoverCause::FiveHourLimit)
    );
    let (notes, _) = crew.leads.handover(GOAL).await;
    let notes: Vec<_> = notes
        .iter()
        .map(|note| (note.text.as_str(), note.cause))
        .collect();
    assert_eq!(notes, [(NOTE, TeamHandoverCause::NearlyFull)]);
    let personal = crew.conversation(moved.chat.as_ref().unwrap()).await;
    personal.lines(hello());
    let brief = entered(&personal, "[Pilot handed over from 駕駛員").await;
    assert!(brief.contains(NOTE), "{brief}");
    // With the brief, else after its turn, in the order they were said.
    let mut went = brief.clone();
    if !brief.contains(WORDS) || !brief.contains(MORE) {
        personal.lines(answered("t1", &brief, "On it."));
    }
    for words in [WORDS, MORE] {
        if !went.contains(words) {
            went = entered(&personal, words).await;
        }
    }
    crew.stop().await;
}

/// A turn news began failed on something that passes, and the lead was to go on in a while: no
/// ask comes between, and the next lead goes on in its place.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_cut_short_before_the_switch_is_the_next_leads_to_go_on_with() {
    let crew = Crew::start(Setup::default()).await;
    crew.leads.time_again([Duration::from_secs(60); 3]);
    crew.leads.time_notes(Duration::from_millis(300));
    let (goal, work) = crew.answered(GOAL).await;
    crew.record(goal.session.as_deref().unwrap());
    crew.core.add_news(GOAL, 41, DONE);
    crew.leads.news(GOAL);
    let update = entered(&work, DONE).await;
    work.lines(failed("t2", &update, PASSING));
    eventually(|| async { crew.core.news_left(GOAL).is_empty() }).await;
    settle().await;
    crew.core
        .set_usage(crew.work, &[(TeamQuotaWindow::FiveHour, 92)]);

    let personal = next_lead(&crew, crew.personal).await;
    assert_eq!(
        crew.goal(GOAL).lead_changes.last().unwrap().cause,
        Some(TeamHandoverCause::NearlyFull)
    );
    assert!(filled(&work).iter().all(|text| !text.contains(ASK)));
    let line = entered(&personal, CONTINUE).await;
    personal.lines(answered("t3", &line, "Half way."));
    settle().await;
    assert_eq!((times(&work), times(&personal)), (0, 1));
    assert_eq!(crew.core.answered().len(), 1, "the person asked nothing");
    crew.stop().await;
}

/// The lead was told to go on as often as it is, in vain. Its note is no answer to the person:
/// the next lead goes on with what they asked before it, and answers them.
#[tokio::test(flavor = "multi_thread")]
async fn what_the_lead_could_not_go_on_with_goes_along_after_its_note() {
    let crew = Crew::start(Setup::default()).await;
    crew.leads.time_again([Duration::from_millis(50); 3]);
    crew.leads.time_notes(Duration::from_secs(60));
    let (goal, work) = crew.answered(GOAL).await;
    crew.record(goal.session.as_deref().unwrap());
    let plugin = filling(&work);
    work.lines(failed("t2", WORDS, PASSING));
    for tried in 1..=3 {
        pressed(&work, 1 + tried).await;
        work.lines(failed(&format!("t{}", 2 + tried), GOES_ON, PASSING));
    }
    drop(plugin);
    crew.core
        .set_usage(crew.work, &[(TeamQuotaWindow::FiveHour, 92)]);
    let ask = entered(&work, ASK).await;
    work.lines(answered("t6", &ask, NOTE));

    let personal = next_lead(&crew, crew.personal).await;
    assert_eq!(crew.core.answered().len(), 1, "not answered yet");
    assert_eq!(crew.leads.handover(GOAL).await.0[0].text, NOTE);
    let line = entered(&personal, CONTINUE).await;
    personal.lines(answered("t7", &line, "Safari works as well."));
    eventually(|| async { crew.core.answered().len() == 2 }).await;
    settle().await;
    assert_eq!((times(&work), times(&personal)), (3, 1));
    crew.stop().await;
}

/// The card the goal was to go to is gone by the time the note is written.
#[tokio::test(flavor = "multi_thread")]
async fn a_lead_that_stays_after_all_goes_on_with_what_its_note_put_off() {
    let crew = Crew::start(Setup::default()).await;
    crew.leads.time_notes(Duration::from_secs(60));
    let (goal, work) = crew.answered(GOAL).await;
    crew.core
        .set_usage(crew.work, &[(TeamQuotaWindow::FiveHour, 92)]);
    let ask = entered(&work, ASK).await;
    work.lines(took("t2", &ask));
    send(&crew, goal.chat.as_ref().unwrap(), "q1", WORDS).await;
    entered(&work, WORDS).await;
    let spoken = crew.core.spoke().len();
    work.lines([user(WORDS), read(WORDS)]);
    until_read(&crew, spoken).await;
    crew.core.remove_card(PERSONAL_CARD);
    work.lines([said("t2", NOTE), turn_end("t2")]);

    let line = entered(&work, STAYS).await;
    assert_eq!(crew.core.answered().len(), 1, "not answered yet");
    work.lines(answered("t3", &line, "Safari works as well."));
    eventually(|| async { crew.core.answered().len() == 2 }).await;
    settle().await;
    assert_eq!(times(&work), 1);
    assert!(!work.is_closed());
    assert_eq!(crew.leads.leading(crew.work), [GOAL]);
    crew.stop().await;
}

/// The window resets while the note is written.
#[tokio::test(flavor = "multi_thread")]
async fn a_lead_with_usage_again_goes_on_with_what_its_note_put_off() {
    let crew = Crew::start(Setup::default()).await;
    crew.leads.time_notes(Duration::from_secs(60));
    let (goal, work) = crew.answered(GOAL).await;
    crew.core
        .set_usage(crew.work, &[(TeamQuotaWindow::FiveHour, 92)]);
    let ask = entered(&work, ASK).await;
    work.lines(took("t2", &ask));
    send(&crew, goal.chat.as_ref().unwrap(), "q1", WORDS).await;
    entered(&work, WORDS).await;
    let spoken = crew.core.spoke().len();
    work.lines([user(WORDS), read(WORDS)]);
    until_read(&crew, spoken).await;
    crew.core
        .set_usage(crew.work, &[(TeamQuotaWindow::FiveHour, 4)]);
    settle().await;
    assert!(
        crew.leads.handover(GOAL).await.1.is_some(),
        "not before its note is written"
    );
    work.lines([said("t2", NOTE), turn_end("t2")]);

    let line = entered(&work, STAYS).await;
    assert_eq!(crew.core.answered().len(), 1, "not answered yet");
    work.lines(answered("t3", &line, "Safari works as well."));
    eventually(|| async { crew.core.answered().len() == 2 }).await;
    until_called_off(&crew).await;
    settle().await;
    assert_eq!(times(&work), 1);
    assert!(!work.is_closed());
    assert_eq!(crew.leads.leading(crew.work), [GOAL]);
    crew.stop().await;
}

/// The goal moves once they open it, and the next lead waits for their word.
#[tokio::test(flavor = "multi_thread")]
async fn what_the_person_stopped_in_the_notes_turn_stays_behind() {
    let crew = Crew::start(Setup::default()).await;
    crew.leads.time_notes(Duration::from_secs(60));
    let (goal, work) = crew.answered(GOAL).await;
    crew.record(goal.session.as_deref().unwrap());
    crew.core
        .set_usage(crew.work, &[(TeamQuotaWindow::FiveHour, 92)]);
    let ask = entered(&work, ASK).await;
    work.lines(took("t2", &ask));
    send(&crew, goal.chat.as_ref().unwrap(), "q1", WORDS).await;
    entered(&work, WORDS).await;
    let spoken = crew.core.spoke().len();
    work.lines([user(WORDS), read(WORDS)]);
    until_read(&crew, spoken).await;
    crew.leads.interrupt(GOAL).await;
    work.line(event(json!({
        "kind": "turn_end", "turn": "t2", "reason": "aborted", "detail": "",
    })));
    settle().await;
    assert!(!work.is_closed(), "stopped, it waits for them");

    crew.leads.open(GOAL).await.unwrap();
    next_lead_waits(&crew, crew.personal).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_note_is_not_asked_for_in_a_turn_the_person_began() {
    let crew = Crew::start(Setup::default()).await;
    crew.leads.time_notes(Duration::from_secs(60));
    let (goal, work) = crew.mid_turn(GOAL).await;
    crew.core
        .set_usage(crew.work, &[(TeamQuotaWindow::FiveHour, 92)]);
    until_planned(&crew).await;
    send(&crew, goal.chat.as_ref().unwrap(), "q1", WORDS).await;
    entered(&work, WORDS).await;
    // The person's turn follows the lead's at once.
    let mut lines = vec![turn_end("t1")];
    lines.extend(took("t2", WORDS));
    work.lines(lines);
    settle().await;
    settle().await;
    assert!(
        filled(&work).iter().all(|text| !text.contains(ASK)),
        "the person's turn is theirs"
    );
    work.line(said("t2", "Safari works as well."));
    work.line(turn_end("t2"));
    entered(&work, ASK).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn two_goals_never_plan_for_the_same_seat() {
    let crew = Crew::start(Setup::default()).await;
    crew.core.edit_card(PERSONAL_CARD, |card| card.seats = 1);
    crew.leads.time_notes(Duration::from_secs(60));
    // Both on Work, each in a turn, so neither goes idle meanwhile.
    let (_, first) = crew.mid_turn(GOAL).await;
    let (_, second) = crew.mid_turn(OTHER).await;
    crew.core
        .set_usage(crew.work, &[(TeamQuotaWindow::FiveHour, 92)]);
    tokio::time::timeout(crate::common::WAIT, async {
        while crew.core.alone().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the goal left without a seat is told of");
    let alone = crew.core.alone();
    assert_eq!(alone.len(), 1, "{alone:?}");
    let (asked, left) = if alone[0].0 == GOAL {
        (&second, &first)
    } else {
        (&first, &second)
    };
    first.line(turn_end("t1"));
    second.line(turn_end("t1"));
    entered(asked, ASK).await;
    settle().await;
    assert!(filled(left).iter().all(|text| !text.contains(ASK)));
    crew.stop().await;
}
