//! A turn that failed on something that passes by itself leaves the goal with its lead, which
//! goes on a little later, a few times in a row, unless something else got it going or stopped
//! it.

use std::time::Duration;

use cm_daemon::testing::ScriptedConversation;

use crate::common::eventually;
use crate::support::{
    Crew, GOAL, Setup, answered, entered, failed, filled, filling, pressed, settle, took, turn_end,
};

/// As Claude Code words it where the service itself holds requests back.
const PASSING: &str = "API Error: Server is temporarily limiting requests (not your usage limit) \
                       · Number of request tokens has exceeded your per-minute rate limit";
const GOES_ON: &str = "[Pilot taken up again: 駕駛員's last turn was cut short by an error that \
                       passes] Continue where you left off.";
const DONE: &str = "[Crew] Fix the redirect: done";
const SOON: Duration = Duration::from_millis(50);
/// Time enough for something else to come first.
const LATER: Duration = Duration::from_millis(600);

fn times(work: &ScriptedConversation) -> usize {
    let filled = filled(work).into_iter();
    filled.filter(|filled| filled.contains(GOES_ON)).count()
}

/// A goal whose lead answered once, and goes on `after` a turn that failed.
async fn goal(after: Duration) -> (Crew, ScriptedConversation) {
    let crew = Crew::start(Setup::default()).await;
    crew.leads.time_again([after; 3]);
    let (_, work) = crew.answered(GOAL).await;
    eventually(|| async { crew.core.answered().len() == 1 }).await;
    settle().await;
    (crew, work)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rate_limit_of_the_service_keeps_the_lead_which_goes_on_by_itself() {
    let (crew, work) = goal(SOON).await;
    let before = crew.goal(GOAL);
    work.lines(failed("t2", "How far is it?", PASSING));
    assert_eq!(entered(&work, GOES_ON).await.trim_end(), GOES_ON);
    work.lines(answered("t3", GOES_ON, "Half way."));
    settle().await;
    let now = crew.goal(GOAL);
    assert_eq!(now.chat, before.chat, "the same conversation");
    assert_eq!(now.lead_changes, before.lead_changes, "on the same lead");
    assert!(crew.core.observed().is_empty(), "whose account may work on");
    assert!(!work.is_closed());
    assert_eq!(times(&work), 1, "a turn that went well ends it");
    crew.stop().await;
}

/// As any turn that read the person's words does: the computer and the phones tell of it.
#[tokio::test(flavor = "multi_thread")]
async fn the_turn_that_goes_on_in_the_end_answers_the_person() {
    let (crew, work) = goal(SOON).await;
    let _plugin = filling(&work);
    work.lines(failed("t2", "How far is it?", PASSING));
    pressed(&work, 2).await;
    work.lines(failed("t3", GOES_ON, PASSING));
    pressed(&work, 3).await;
    settle().await;
    assert_eq!(crew.core.answered().len(), 1, "not answered yet");
    work.lines(answered("t4", GOES_ON, "Half way."));
    eventually(|| async { crew.core.answered().len() == 2 }).await;
    // Told once: what fails after that without their words answers nobody.
    work.lines(failed("t5", GOES_ON, PASSING));
    pressed(&work, 4).await;
    work.lines(answered("t6", GOES_ON, "All of it."));
    settle().await;
    assert_eq!(crew.core.answered().len(), 2);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn it_goes_on_only_a_few_times_in_a_row() {
    let (crew, work) = goal(SOON).await;
    let _plugin = filling(&work);
    work.lines(failed("t2", "How far is it?", PASSING));
    for tried in 1..=3 {
        pressed(&work, 1 + tried).await;
        assert_eq!(times(&work), tried);
        work.lines(failed(&format!("t{}", 2 + tried), GOES_ON, PASSING));
    }
    settle().await;
    assert_eq!(times(&work), 3, "then it waits for news or the person");
    // Once a turn went well, the next failure is the first again.
    work.lines(answered("t6", "And now?", "Half way."));
    settle().await;
    work.lines(failed("t7", "Go on", PASSING));
    eventually(|| async { times(&work) == 4 }).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn it_is_not_told_so_once_news_got_it_going() {
    let (crew, work) = goal(LATER).await;
    work.lines(failed("t2", "How far is it?", PASSING));
    crew.core.add_news(GOAL, 41, DONE);
    crew.leads.news(GOAL);
    let update = entered(&work, DONE).await;
    work.lines(took("t3", &update));
    // Due while that turn runs, and never after it.
    tokio::time::sleep(LATER * 3 / 2).await;
    work.line(turn_end("t3"));
    settle().await;
    assert_eq!(times(&work), 0);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_persons_stop_comes_before_it() {
    let (crew, work) = goal(LATER).await;
    work.lines(failed("t2", "How far is it?", PASSING));
    settle().await;
    crew.leads.interrupt(GOAL).await;
    tokio::time::sleep(LATER).await;
    assert_eq!(times(&work), 0);
    crew.stop().await;
}

/// They wait for no answer any more, whatever the lead does next.
#[tokio::test(flavor = "multi_thread")]
async fn what_the_person_stopped_is_owed_no_answer() {
    let (crew, work) = goal(Duration::from_secs(60)).await;
    work.lines(failed("t2", "How far is it?", PASSING));
    settle().await;
    crew.leads.interrupt(GOAL).await;
    crew.leads.open(GOAL).await.unwrap();
    crew.core.add_news(GOAL, 41, DONE);
    crew.leads.news(GOAL);
    let update = entered(&work, DONE).await;
    work.lines(answered("t3", &update, "Good."));
    settle().await;
    assert_eq!(crew.core.answered().len(), 1);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn while_all_work_is_paused_it_waits() {
    let (crew, work) = goal(SOON).await;
    crew.core.set_paused(true);
    work.lines(failed("t2", "How far is it?", PASSING));
    settle().await;
    assert_eq!(times(&work), 0);
    crew.core.set_paused(false);
    entered(&work, GOES_ON).await;
    crew.stop().await;
}

/// What only another prompt, or the person, helps is not tried again as it is.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_that_fails_the_same_again_is_left_to_the_person() {
    let (crew, work) = goal(SOON).await;
    work.lines(failed("t2", "Read all of it", "Prompt is too long"));
    settle().await;
    assert_eq!(times(&work), 0);
    crew.stop().await;
}
