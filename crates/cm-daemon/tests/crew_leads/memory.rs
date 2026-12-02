//! A lead's Linux starts only with memory for it, as the tasks' do: the goal waits and says so,
//! the person's own goes ahead, and what nobody waits for starts one after another.

use std::time::Duration;

use cm_proto::{CrewGoalWaitReason, CrewShortage};

use crate::common::eventually;
use crate::support::{Crew, GOAL, OTHER, PERSONAL_CARD, Setup, entered, hello};

const DONE: &str = "[Crew] Fix the redirect: done";

fn why(crew: &Crew, goal: &str) -> Option<CrewGoalWaitReason> {
    crew.goal(goal).waiting.map(|waiting| waiting.reason)
}

#[tokio::test(flavor = "multi_thread")]
async fn news_wakes_a_goal_only_with_memory_for_its_lead() {
    let crew = Crew::start(Setup::default()).await;
    crew.answered(GOAL).await;
    crew.until_idle(GOAL).await;
    let before = crew.core.admissions().len();
    crew.core.set_short(Some(CrewShortage::Linux));
    crew.core.add_news(GOAL, 41, DONE);
    crew.leads.news(GOAL);
    let waiting = crew.until_waiting(GOAL).await;
    let waiting = waiting.waiting.unwrap();
    assert_eq!(waiting.reason, CrewGoalWaitReason::Memory);
    assert_eq!(waiting.short, Some(CrewShortage::Linux), "and whose");
    assert_eq!(waiting.worker.unwrap().name, "Work");
    assert!(crew.goal(GOAL).chat.is_none() && crew.goal(GOAL).lead_changes.is_empty());
    crew.core.set_short(None);
    crew.leads.recheck();
    let goal = crew.until_on(GOAL, crew.work).await;
    let asked = crew.core.admissions()[before];
    assert_eq!((asked.account, asked.is_person), (crew.work, false));
    let again = crew.conversation(goal.chat.as_ref().unwrap()).await;
    again.lines(hello());
    entered(&again, DONE).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_persons_message_waits_for_memory_saying_so_and_goes_by_itself() {
    let crew = Crew::start(Setup::default()).await;
    crew.answered(GOAL).await;
    crew.until_idle(GOAL).await;
    let before = crew.core.admissions().len();
    crew.core.set_short(Some(CrewShortage::Computer));
    crew.leads.say(GOAL, "k1", "Where are we?").await.unwrap();
    crew.until_waiting(GOAL).await;
    assert_eq!(why(&crew, GOAL), Some(CrewGoalWaitReason::Memory));
    assert_eq!(crew.goal(GOAL).waiting_messages.len(), 1, "shown meanwhile");
    crew.core.set_short(None);
    let goal = crew.until_on(GOAL, crew.work).await;
    assert!(crew.core.admissions()[before].is_person);
    let again = crew.conversation(goal.chat.as_ref().unwrap()).await;
    again.lines(hello());
    entered(&again, "Where are we?").await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn several_goals_with_news_start_one_linux_after_another() {
    let crew = Crew::start(Setup::default()).await;
    for (id, account) in [(GOAL, crew.work), (OTHER, crew.personal)] {
        crew.add_goal(id);
        crew.core.edit_goal(id, |goal| {
            goal.lead = Some(account);
            goal.state = cm_proto::CrewGoalState::Idle;
        });
        crew.core.add_news(id, 41, DONE);
    }
    let between = Duration::from_millis(1200);
    crew.leads.time_boots(between);
    crew.leads.news(GOAL);
    crew.leads.news(OTHER);
    eventually(|| async { crew.core.admissions().len() == 1 }).await;
    eventually(|| async {
        [GOAL, OTHER]
            .into_iter()
            .any(|goal| why(&crew, goal) == Some(CrewGoalWaitReason::Memory))
    })
    .await;
    eventually(|| async { crew.core.admissions().len() == 2 }).await;
    let asked = crew.core.admissions();
    assert!(asked[1].at - asked[0].at >= between, "{asked:?}");
    assert_ne!(asked[0].account, asked[1].account);
    crew.until_on(GOAL, crew.work).await;
    crew.until_on(OTHER, crew.personal).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_persons_own_does_not_wait_its_turn() {
    let crew = Crew::start(Setup::default()).await;
    crew.leads.time_boots(Duration::from_secs(60));
    crew.start_goal(GOAL, "Fix the login page").await;
    crew.until_on(GOAL, crew.work).await;
    crew.add_goal(OTHER);
    crew.core
        .edit_goal(OTHER, |goal| goal.wanted = Some(PERSONAL_CARD.into()));
    crew.leads.start(OTHER, "Fix the tests").await.unwrap();
    crew.until_on(OTHER, crew.personal).await;
    crew.stop().await;
}
