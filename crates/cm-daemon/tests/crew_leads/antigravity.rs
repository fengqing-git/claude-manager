//! A goal that an account's Antigravity leads (`crew/lead/antigravity.rs`,
//! `crew/lead/live/antigravity.rs`): a used-up group, an account that was turned down and a
//! conversation that did not begin leave it to the next lead card, and nothing tries them again
//! by itself; a turn that failed on something that is over by itself is gone on with a little
//! later; the person's no ends a turn and nothing else; and where no place is left in its account
//! the goal waits for one. The look at the goals from time to time is off here, or it would hide
//! a step nobody takes.

use std::time::Duration;

use cm_client::{Client, ConnectOptions};
use cm_daemon::testing::{AgyHeard, ScriptedConversation, hear_of_agy};
use cm_model::Provider;
use cm_proto::chat::notice;
use cm_proto::{
    ApiError, ClientKind, CrewGoalState, CrewGoalWaitReason, CrewGoalWaiting, ErrorCode,
    ProviderProblem, ProviderTarget, SetProviderChatLimit, TeamHandoverCause, TeamMemberRef,
    method,
};
use jiff::{SignedDuration, Timestamp};
use serde_json::json;

use crate::again::{DONE, GOES_ON, count, next_lead, times};
use crate::support::{
    Crew, GOAL, LIMIT, OTHER, PERSONAL_CARD, Setup, WORK_CARD, answered, entered, event,
    failed_end, filling, hello, pressed, settle, took, turn_end, until_closed,
};

/// Longer than a test takes.
const MUCH_LATER: Duration = Duration::from_secs(600);
const SOON: Duration = Duration::from_millis(50);
const NOT_REACHED: &str = "Connection lost · There was a network issue connecting to the server, \
                           please try again.";
const NO_ROOM: &str = "Overloaded · Error 429, Message: No capacity available for this model on \
                       the server, Status: RESOURCE_EXHAUSTED, Details: \
                       [MODEL_CAPACITY_EXHAUSTED]";
/// Of a used-up limit nobody named the end of.
const NO_END: [(&str, &str); 3] = [
    (notice::KIND, notice::USAGE_LIMIT),
    (notice::GROUP, "gemini"),
    (
        notice::DETAIL,
        "You have exhausted your quota on this model.",
    ),
];

async fn led(has_personal: bool) -> Crew {
    let crew = Crew::start(Setup {
        provider: Provider::Antigravity,
        has_personal,
        tick: MUCH_LATER,
        ..Setup::default()
    })
    .await;
    crew.leads.time_again([SOON; 3]);
    crew
}

fn agy(crew: &Crew) -> TeamMemberRef {
    TeamMemberRef::Antigravity(crew.work)
}

/// Its first turn fails, with a notice of those `params`.
fn fails(work: &ScriptedConversation, params: &[(&str, &str)]) {
    fails_in(work, "t1", params);
}

fn fails_in(work: &ScriptedConversation, turn: &str, params: &[(&str, &str)]) {
    work.notice(notice::TURN_ERROR, params);
    work.line(failed_end(turn, ""));
}

async fn waits(crew: &Crew, goal: &str) -> CrewGoalWaiting {
    let goal = crew.until_waiting(goal).await;
    assert!(goal.chat.is_none() && goal.host.is_none(), "{goal:?}");
    goal.waiting.expect("it says why")
}

/// Whatever the App looks at, `GOAL` waits as it did and nothing is started for it.
async fn nothing_tries_again(crew: &Crew) {
    let (before, started) = (crew.goal(GOAL).waiting, crew.runners.count());
    for _ in 0..3 {
        crew.leads.recheck();
        settle().await;
    }
    assert_eq!(crew.runners.count(), started);
    assert_eq!(crew.goal(GOAL).waiting, before);
}

fn in_hours(hours: i64) -> Timestamp {
    let at = Timestamp::now() + SignedDuration::from_hours(hours);
    Timestamp::from_second(at.as_second()).unwrap()
}

/// The app's window, which alone may change an account's Antigravity.
async fn window(crew: &Crew) -> Client {
    let options = ConnectOptions::existing(ClientKind::Gui, crew.daemon.paths.socket());
    Client::connect(&options).await.unwrap()
}

async fn lets(crew: &Crew, limit: u32) {
    window(crew)
        .await
        .call::<method::ProviderSetChatLimit>(SetProviderChatLimit {
            instance: crew.work.to_string(),
            provider: Provider::Antigravity,
            limit: Some(limit),
        })
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn it_leads_a_goal_and_reads_the_news_of_its_tasks() {
    let crew = led(true).await;
    let (goal, work) = crew.answered(GOAL).await;
    assert_eq!(goal.lead, Some(crew.work));
    assert_eq!(crew.leads.led_by(&agy(&crew)), [GOAL]);
    settle().await;
    crew.core.add_news(GOAL, 41, DONE);
    crew.leads.news(GOAL);
    let update = entered(&work, DONE).await;
    work.lines(answered("t2", &update, "Merged it."));
    settle().await;
    assert_eq!(crew.core.news_left(GOAL), [0; 0]);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_used_up_group_leaves_the_goal_to_the_next_lead_card() {
    let crew = led(true).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    let resets_at = in_hours(3).to_string();
    fails(
        &work,
        &[
            (notice::KIND, notice::USAGE_LIMIT),
            (notice::GROUP, "gemini"),
            (notice::WINDOW, "five_hour"),
            (notice::RESETS_AT, &resets_at),
        ],
    );
    let next = next_lead(&crew, crew.personal).await;
    until_closed(&work).await;
    let brief = entered(&next, "[Pilot handed over from 駕駛員").await;
    assert!(brief.contains("Fix the login page"), "{brief}");
    let goal = crew.goal(GOAL);
    let change = goal.lead_changes.last().unwrap();
    assert_eq!(change.cause, Some(TeamHandoverCause::FiveHourLimit));
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn alone_at_its_limit_it_says_until_when_and_is_not_tried_before() {
    let crew = led(false).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    let until = in_hours(3);
    let resets_at = until.to_string();
    fails(
        &work,
        &[
            (notice::KIND, notice::USAGE_LIMIT),
            (notice::GROUP, "gemini"),
            (notice::RESETS_AT, &resets_at),
            // As with a model that has no room just now.
            (notice::DETAIL, "Error 429, RESOURCE_EXHAUSTED"),
        ],
    );
    let waiting = waits(&crew, GOAL).await;
    assert_eq!(waiting.reason, CrewGoalWaitReason::Resting);
    assert_eq!(waiting.until, Some(until));
    assert_eq!(waiting.worker.unwrap().worker, agy(&crew));
    until_closed(&work).await;
    nothing_tries_again(&crew).await;
    crew.stop().await;
}

/// Nothing tries that by the clock, so that the goal names no time either.
#[tokio::test(flavor = "multi_thread")]
async fn alone_at_a_limit_without_an_end_it_names_none_and_goes_on_once_that_is_over() {
    let crew = led(false).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    fails(&work, &NO_END);
    let waiting = waits(&crew, GOAL).await;
    assert_eq!(waiting.reason, CrewGoalWaitReason::Resting);
    assert_eq!(waiting.until, None, "nobody said until when");
    assert_eq!(waiting.worker.unwrap().worker, agy(&crew));
    until_closed(&work).await;
    nothing_tries_again(&crew).await;

    crew.core.end_limits(&agy(&crew));
    crew.leads.recheck();
    crew.until_on(GOAL, crew.work).await;
    crew.stop().await;
}

/// Only the person puts it to another account's, which could have taken it.
#[tokio::test(flavor = "multi_thread")]
async fn at_its_limit_it_leaves_the_goal_to_no_other_accounts_antigravity() {
    let crew = Crew::start(Setup {
        provider: Provider::Antigravity,
        personal_provider: Provider::Antigravity,
        tick: MUCH_LATER,
        ..Setup::default()
    })
    .await;
    let (_, work) = crew.mid_turn(GOAL).await;
    fails(&work, &NO_END);
    let waiting = waits(&crew, GOAL).await;
    assert_eq!(waiting.reason, CrewGoalWaitReason::Resting);
    assert_eq!(waiting.worker.unwrap().worker, agy(&crew));
    until_closed(&work).await;
    nothing_tries_again(&crew).await;

    crew.core.edit_card(WORK_CARD, |card| card.is_held = true);
    crew.leads.recheck();
    crew.until_on(GOAL, crew.personal).await;
    crew.stop().await;
}

/// Its program ends the whole turn with a no, as if somebody had stopped it.
#[tokio::test(flavor = "multi_thread")]
async fn the_persons_no_to_a_command_does_not_stop_the_goal() {
    let crew = led(true).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    work.notice(notice::TURN_STOPPED_BY_DENIAL, &[]);
    work.line(event(json!({
        "kind": "turn_end", "turn": "t1", "reason": "aborted", "detail": "",
    })));
    let told = entered(&work, "the user turned down what").await;
    work.lines(answered("t2", &told, "I go on without it."));
    settle().await;
    crew.core.add_news(GOAL, 41, DONE);
    crew.leads.news(GOAL);
    entered(&work, DONE).await;
    let goal = crew.goal(GOAL);
    assert_eq!(goal.state, CrewGoalState::Running);
    assert!(goal.lead_changes.is_empty(), "{:?}", goal.lead_changes);
    crew.stop().await;
}

/// As with the others' leads: three times in a row at most, then it waits for news or the person.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_that_failed_on_what_passes_is_gone_on_with_a_few_times_in_a_row() {
    let crew = led(true).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    let _plugin = filling(&work);
    fails(&work, &[(notice::DETAIL, NOT_REACHED)]);
    for (tried, words) in (1..).zip([NO_ROOM, NOT_REACHED, NO_ROOM]) {
        pressed(&work, 1 + tried).await;
        assert_eq!(count(&work, GOES_ON), tried);
        let turn = format!("t{}", 1 + tried);
        work.lines(took(&turn, GOES_ON));
        fails_in(&work, &turn, &[(notice::DETAIL, words)]);
    }
    for _ in 0..3 {
        settle().await;
    }
    assert_eq!(times(&work), 3);
    let goal = crew.goal(GOAL);
    assert!(goal.lead_changes.is_empty(), "{:?}", goal.lead_changes);
    crew.stop().await;
}

/// Each would be over by itself, were it another program's.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_that_failed_is_not_gone_on_with_by_itself() {
    let crew = led(true).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    let kept_retrying = (notice::KIND, notice::KEPT_RETRYING);
    let failures: [&[(&str, &str)]; 5] = [
        &[
            kept_retrying,
            (notice::DETAIL, "API Error: 503 · overloaded"),
        ],
        &[kept_retrying, (notice::DETAIL, NOT_REACHED)],
        &[(notice::DETAIL, "API Error: 503 · overloaded")],
        &[(notice::DETAIL, "Error 403, Message: Permission denied")],
        &[(
            notice::DETAIL,
            "SSL certificate error · Unable to establish a secure connection due to a TLS \
             certificate error.",
        )],
    ];
    for (failed, params) in failures.into_iter().enumerate() {
        let turn = format!("t{}", failed + 1);
        if failed > 0 {
            work.lines(took(&turn, "And now?"));
        }
        fails_in(&work, &turn, params);
        for _ in 0..3 {
            settle().await;
        }
        assert_eq!(times(&work), 0, "{params:?}");
    }
    let goal = crew.goal(GOAL);
    assert!(goal.lead_changes.is_empty(), "{:?}", goal.lead_changes);
    crew.leads.say(GOAL, "k1", "Try again").await.unwrap();
    entered(&work, "Try again").await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_google_suspended_leaves_the_goal_and_is_not_tried_again() {
    let crew = led(false).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    fails(
        &work,
        &[
            (notice::KIND, notice::SUSPENDED),
            (notice::DETAIL, "This account was suspended."),
        ],
    );
    let waiting = waits(&crew, GOAL).await;
    assert_eq!(waiting.reason, CrewGoalWaitReason::Unavailable);
    assert_eq!(crew.core.workers_observed(), [(agy(&crew), true)]);
    until_closed(&work).await;
    nothing_tries_again(&crew).await;
    crew.stop().await;
}

/// It says that nobody is signed in to Antigravity, and goes on once somebody is.
#[tokio::test(flavor = "multi_thread")]
async fn signed_out_it_waits_until_somebody_signs_in() {
    let crew = led(false).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    let data = crew.daemon.paths.data_dir();
    hear_of_agy(data, crew.work, AgyHeard::SignedOut).unwrap();
    fails(&work, &[(notice::KIND, notice::SIGNED_OUT)]);
    let waiting = waits(&crew, GOAL).await;
    assert_eq!(waiting.reason, CrewGoalWaitReason::SignedOut);
    assert_eq!(waiting.worker.unwrap().worker, agy(&crew));
    nothing_tries_again(&crew).await;
    window(&crew)
        .await
        .call::<method::ProviderRefresh>(ProviderTarget {
            instance: crew.work.to_string(),
            provider: Provider::Antigravity,
        })
        .await
        .unwrap();
    crew.until_on(GOAL, crew.work).await;
    crew.stop().await;
}

/// As after the daemon started again: the crew remembers nothing of a turn that was turned down,
/// and its account alone knows.
#[tokio::test(flavor = "multi_thread")]
async fn what_its_account_knows_against_it_keeps_a_goal_from_trying() {
    let suspended = ProviderProblem::Suspended {
        words: "This account was suspended.".into(),
        appeal_page: None,
        at: Timestamp::now(),
    };
    for (heard, reason) in [
        (AgyHeard::SignedOut, CrewGoalWaitReason::SignedOut),
        (
            AgyHeard::Problem(suspended),
            CrewGoalWaitReason::Unavailable,
        ),
    ] {
        let crew = led(false).await;
        hear_of_agy(crew.daemon.paths.data_dir(), crew.work, heard).unwrap();
        crew.start_goal(GOAL, "Fix the login page").await;
        let waiting = waits(&crew, GOAL).await;
        assert_eq!(waiting.reason, reason);
        assert_eq!(waiting.worker.unwrap().worker, agy(&crew));
        assert_eq!(crew.runners.count(), 0, "nothing was opened to find out");
        nothing_tries_again(&crew).await;
        crew.stop().await;
    }
}

/// The person's word when they put it on a card; without it, it says where to give that.
#[tokio::test(flavor = "multi_thread")]
async fn it_is_told_that_it_may_work_there_only_where_the_person_said_so() {
    let crew = led(false).await;
    let goal = crew.start_goal(OTHER, "Fix the login page").await;
    let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
    assert!(!work.trusts_folder());
    let untrusted = ApiError::new(ErrorCode::ProviderFolderNotTrusted, "not trusted")
        .with_param("folder", crew.folder());
    work.not_begun(untrusted);
    let waiting = waits(&crew, OTHER).await;
    assert_eq!(waiting.reason, CrewGoalWaitReason::Unavailable);
    let detail = waiting.detail.unwrap();
    assert!(detail.contains(&crew.folder()), "{detail}");
    assert!(detail.contains("starting a conversation"), "{detail}");
    crew.stop().await;

    let crew = led(false).await;
    crew.core.let_work(agy(&crew));
    let (_, work) = crew.running(GOAL).await;
    assert!(work.trusts_folder());
    crew.stop().await;
}

/// Said by its runner, which found no place for its program.
#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_that_got_no_place_waits_for_one_with_its_lead() {
    let crew = led(true).await;
    let (_, work) = crew.answered(GOAL).await;
    settle().await;
    work.not_begun(ApiError::new(ErrorCode::ChatLimitReached, "at most 2"));
    let waiting = waits(&crew, GOAL).await;
    assert_eq!(waiting.reason, CrewGoalWaitReason::Chats);
    assert_eq!(waiting.worker.unwrap().worker, agy(&crew));
    let goal = crew.goal(GOAL);
    assert!(goal.lead_changes.is_empty(), "{:?}", goal.lead_changes);
    crew.stop().await;
}

/// The other goal's turn ends: nothing else tells the one that waits.
#[tokio::test(flavor = "multi_thread")]
async fn beyond_its_accounts_limit_a_goal_waits_until_a_turn_is_over() {
    let crew = led(true).await;
    lets(&crew, 1).await;
    let (_, work) = crew.mid_turn(OTHER).await;
    crew.add_goal(GOAL);
    crew.core.edit_goal(GOAL, |goal| {
        goal.lead = Some(crew.work);
        goal.lead_provider = Provider::Antigravity;
    });
    crew.leads.start(GOAL, "Write the notes").await.unwrap();
    let waiting = waits(&crew, GOAL).await;
    assert_eq!(waiting.reason, CrewGoalWaitReason::Chats);
    assert_eq!(waiting.worker.unwrap().worker, agy(&crew));
    work.line(turn_end("t1"));
    let goal = crew.until_on(GOAL, crew.work).await;
    let next = crew.conversation(goal.chat.as_ref().unwrap()).await;
    next.lines(hello());
    entered(&next, "Write the notes").await;
    assert_eq!(count(&next, "Write the notes"), 1);
    crew.stop().await;
}

/// Its limit is about its own conversations alone.
#[tokio::test(flavor = "multi_thread")]
async fn its_limit_holds_up_no_claude() {
    let crew = led(true).await;
    lets(&crew, 1).await;
    let (_, _work) = crew.mid_turn(OTHER).await;
    // A new goal is nobody's yet: the next lead card takes it at once.
    crew.start_goal(GOAL, "Write the notes").await;
    crew.until_on(GOAL, crew.personal).await;
    crew.stop().await;
}

/// At its limit a Claude leaves the goal to no other agent by itself, as with a Codex: the person
/// puts it there.
#[tokio::test(flavor = "multi_thread")]
async fn it_takes_a_goal_over_from_a_claude_where_the_person_says_so() {
    let crew = led(true).await;
    crew.core.edit_card(WORK_CARD, |card| card.is_held = true);
    let (goal, claude) = crew.mid_turn(GOAL).await;
    assert_eq!(goal.lead, Some(crew.personal));
    crew.core.edit_card(WORK_CARD, |card| card.is_held = false);
    claude.line(failed_end("t1", LIMIT));
    let waiting = waits(&crew, GOAL).await;
    assert_eq!(waiting.reason, CrewGoalWaitReason::Resting);
    let own = TeamMemberRef::Account(crew.personal);
    assert_eq!(waiting.worker.unwrap().worker, own);

    crew.core
        .edit_card(PERSONAL_CARD, |card| card.is_held = true);
    crew.leads.recheck();
    let next = next_lead(&crew, crew.work).await;
    let brief = entered(&next, "[Pilot handed over from 駕駛員 2").await;
    next.lines(took("t1", &brief));
    settle().await;
    assert_eq!(crew.leads.led_by(&agy(&crew)), [GOAL]);
    crew.stop().await;
}
