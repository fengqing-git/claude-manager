//! A goal's first message and take-up: on the first lead that can take it, with its own tools
//! and instructions, full access and the card's own model; opened and resumed later.

use cm_proto::{CrewGoalState, InstanceTarget, method};

use crate::support::{
    Crew, GOAL, OTHER, PERSONAL_CARD, Setup, WORK_CARD, answered, entered, hello,
};

#[tokio::test(flavor = "multi_thread")]
async fn a_goal_starts_on_the_first_lead_that_can_take_it() {
    let crew = Crew::start(Setup {
        seats: 1,
        ..Setup::default()
    })
    .await;
    let goal = crew.start_goal(GOAL, "Fix the login page").await;
    assert_eq!(goal.state, CrewGoalState::Starting);
    assert_eq!(goal.lead, Some(crew.work));
    let chat = goal.chat.clone().unwrap();
    assert_eq!(chat.instance, Crew::instance(crew.work));
    assert!(goal.host.is_some(), "the app can watch its terminal");
    assert_eq!(goal.session.as_deref(), Some(chat.session.as_str()));
    assert!(goal.lead_changes.is_empty());
    let work = crew.conversation(&chat).await;
    let started = work.started_with();
    assert_eq!(started["isResumed"], false);
    assert_eq!(started["session"], chat.session.as_str());
    assert_eq!(started["mode"], "bypass", "full access");
    let instructions = started["leadInstructions"].as_str().unwrap();
    for words in [
        "You are 駕駛員, the pilot (駕駛員) of one goal in Claude Manager: \"Fix the login page\"",
        "- 前端: Codex, 2 seats free",
        "Build with just build.",
    ] {
        assert!(instructions.contains(words), "{words}: {instructions}");
    }
    assert!(instructions.len() < 6 * 1024, "{}", instructions.len());
    for secret in [
        crew.daemon.home().to_str().unwrap().to_owned(),
        crew.work.to_string(),
        crew.personal.to_string(),
        "Personal".to_owned(),
    ] {
        assert!(
            !instructions.contains(&secret),
            "nothing of the accounts in it: {secret}"
        );
    }
    let server = work.lead_server().unwrap();
    assert!(
        server.starts_with(&format!("builtin:crew/lead/{GOAL}/")),
        "{server}"
    );
    assert!(crew.core.is_granted(&server));
    assert_eq!(crew.leads.leading(crew.work), [GOAL]);
    work.lines(hello());
    crew.until_running(GOAL).await;
    entered(&work, "Fix the login page").await;
    // Work's card has no seat left: the next goal goes to Personal's.
    let second = crew.start_goal(OTHER, "Write the release notes").await;
    assert_eq!(second.lead, Some(crew.personal));
    assert_eq!(second.chat.unwrap().instance, Crew::instance(crew.personal));
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_lead_card_the_person_asked_for_takes_a_new_goal() {
    let crew = Crew::start(Setup::default()).await;
    crew.add_goal(GOAL);
    crew.core.edit_goal(GOAL, |goal| {
        goal.wanted = Some(PERSONAL_CARD.into());
    });
    crew.leads.start(GOAL, "Fix the login page").await.unwrap();
    assert_eq!(crew.goal(GOAL).lead, Some(crew.personal));
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn two_goals_starting_at_once_never_share_one_cards_last_seat() {
    let crew = Crew::start(Setup {
        seats: 1,
        ..Setup::default()
    })
    .await;
    let (first, second) = tokio::join!(
        crew.start_goal(GOAL, "Goal A"),
        crew.start_goal(OTHER, "Goal B")
    );
    let mut leads = [first.lead.unwrap(), second.lead.unwrap()];
    leads.sort();
    let mut both = [crew.work, crew.personal];
    both.sort();
    assert_eq!(leads, both, "one each");
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lead_starts_on_its_cards_own_model_and_effort() {
    let crew = Crew::start(Setup::default()).await;
    crew.core.edit_card(WORK_CARD, |card| {
        card.model = Some("opus".into());
        card.effort = Some("max".into());
    });
    let goal = crew.start_goal(GOAL, "Fix the login page").await;
    let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
    let started = work.started_with();
    assert_eq!(
        (&started["model"], &started["effort"]),
        (&serde_json::json!("opus"), &serde_json::json!("max"))
    );
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_idle_goal_goes_on_in_the_same_session_on_its_last_lead() {
    let crew = Crew::start(Setup::default()).await;
    crew.add_goal(GOAL);
    crew.core.edit_goal(GOAL, |goal| {
        goal.wanted = Some(PERSONAL_CARD.into());
    });
    crew.leads.start(GOAL, "Fix the login page").await.unwrap();
    let goal = crew.goal(GOAL);
    let chat = goal.chat.clone().unwrap();
    let personal = crew.conversation(&chat).await;
    personal.lines(hello());
    crew.until_running(GOAL).await;
    entered(&personal, "Fix the login page").await;
    personal.lines(answered("t1", "Fix the login page", "Done."));
    let idle = crew.until_idle(GOAL).await;
    assert!(idle.chat.is_none() && idle.host.is_none());
    assert!(personal.is_closed(), "idle long enough: its program ended");
    crew.leads.open(GOAL).await.unwrap();
    let opened = crew.goal(GOAL);
    assert_eq!(opened.chat.as_ref(), Some(&chat), "same lead, same session");
    let again = crew.conversation(&chat).await;
    assert_eq!(again.started_with()["isResumed"], true);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lead_gets_the_goals_folder_as_it_takes_the_goal() {
    let crew = Crew::start(Setup {
        is_personal_shared: false,
        ..Setup::default()
    })
    .await;
    crew.core.remove_card(WORK_CARD);
    let goal = crew.start_goal(GOAL, "Fix the login page").await;
    assert_eq!(goal.lead, Some(crew.personal), "not passed over");
    let folders = crew.cli.call::<method::FolderList>(()).await.unwrap();
    let project = crew.folder();
    let folder = folders
        .iter()
        .find(|folder| folder.path == project)
        .unwrap();
    assert!(folder.instances.contains(&crew.personal), "shared with it");
    assert!(
        !folder.read_only.contains(&crew.personal),
        "able to change it"
    );
    assert_eq!(folder.shared_for_tasks.len(), 1);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_lead_counts_toward_its_accounts_task_limit() {
    let crew = Crew::start(Setup::default()).await;
    let data = crew.daemon.paths.data_dir().to_owned();
    let counted = |id| cm_daemon::testing::sub_sessions(&data, id);
    assert_eq!(counted(crew.work), Some(0));
    let (_, work) = crew.answered(GOAL).await;
    assert_eq!(counted(crew.work), Some(1));
    assert_eq!(counted(crew.personal), Some(0));
    crew.leads.archive(GOAL);
    crew.until_idle(GOAL).await;
    assert!(work.is_closed());
    assert_eq!(counted(crew.work), Some(0), "given back once it ended");
    crew.stop().await;
}

/// A goal of the old 協作, which ran before, on Work, with a note of the conversion.
async fn converted(crew: &Crew, note: &str) {
    crew.add_goal(GOAL);
    crew.core.edit_goal(GOAL, |goal| {
        goal.state = CrewGoalState::Idle;
        goal.session = Some(OLD_SESSION.into());
        goal.lead = Some(crew.work);
    });
    crew.core.set_conversion_note(GOAL, note);
    crew.record(OLD_SESSION);
}

const OLD_SESSION: &str = "3eaf9c51-b04d-4f6e-8182-4d5e6f708192";
const NOTE: &str = "Two tasks stopped when Claude Manager changed.";

/// What its lead was told, if it was.
fn note_in(conversation: &cm_daemon::testing::ScriptedConversation) -> bool {
    let started = conversation.started_with();
    let instructions = started["leadInstructions"].as_str().unwrap().to_owned();
    let is_told = instructions.contains(NOTE);
    assert_eq!(
        is_told,
        instructions.contains("Do nothing on account of it"),
        "{instructions}"
    );
    is_told
}

#[tokio::test(flavor = "multi_thread")]
async fn opening_a_converted_goal_starts_no_turn() {
    let crew = Crew::start(Setup::default()).await;
    converted(&crew, NOTE).await;
    crew.leads.open(GOAL).await.unwrap();
    let chat = crew.goal(GOAL).chat.unwrap();
    assert_eq!(chat.session, OLD_SESSION, "its conversation stays");
    let work = crew.conversation(&chat).await;
    assert_eq!(work.started_with()["isResumed"], true);
    work.lines(hello());
    crew.until_running(GOAL).await;
    assert!(note_in(&work), "to know, with its instructions");
    crate::support::settle().await;
    assert!(
        crate::support::filled(&work).is_empty(),
        "nothing goes into the box: {:?}",
        crate::support::filled(&work)
    );
    // Nobody said anything: it waits for the next take-up, over a restart too.
    crew.until_idle(GOAL).await;
    let crew = crew.restarted().await;
    crew.leads.open(GOAL).await.unwrap();
    let again = crew.conversation(&chat).await;
    assert!(note_in(&again));
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_note_of_the_conversion_goes_along_with_the_persons_words_once() {
    let crew = Crew::start(Setup::default()).await;
    converted(&crew, NOTE).await;
    crew.leads.say(GOAL, "k1", "How far is it?").await.unwrap();
    let chat = crew
        .until(GOAL, "taken up", |goal| goal.chat.is_some())
        .await
        .chat
        .unwrap();
    let work = crew.conversation(&chat).await;
    work.lines(hello());
    assert!(note_in(&work));
    let words = entered(&work, "How far is it?").await;
    assert_eq!(words.trim(), "How far is it?", "the person's words alone");
    // The account stops before Claude Code read them: both wait for the next take-up.
    work.account_stopping();
    crew.until_idle(GOAL).await;
    crew.leads.open(GOAL).await.unwrap();
    let again = crew.conversation(&chat).await;
    again.lines(hello());
    assert!(note_in(&again));
    entered(&again, "How far is it?").await;
    again.lines(answered("t1", "How far is it?", "Here is where it stands."));
    crew.until_idle(GOAL).await;
    crew.leads.open(GOAL).await.unwrap();
    let third = crew.conversation(&chat).await;
    third.lines(hello());
    crew.until_running(GOAL).await;
    assert!(!note_in(&third), "once");
    crate::support::settle().await;
    assert!(crate::support::filled(&third).is_empty());
    let index = crew
        .cli
        .call::<method::ConversationsIndex>(InstanceTarget {
            instance: crew.work.to_string(),
        })
        .await
        .unwrap();
    assert!(
        index
            .conversations
            .iter()
            .all(|listed| listed.session != OLD_SESSION),
        "the goal's, in no account's list"
    );
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_note_of_the_conversion_goes_along_with_news() {
    let crew = Crew::start(Setup::default()).await;
    converted(&crew, NOTE).await;
    crew.core.add_news(GOAL, 7, "[Crew update] a task is done");
    crew.leads.news(GOAL);
    let chat = crew
        .until(GOAL, "taken up", |goal| goal.chat.is_some())
        .await
        .chat
        .unwrap();
    let work = crew.conversation(&chat).await;
    work.lines(hello());
    assert!(note_in(&work));
    let news = entered(&work, "a task is done").await;
    assert!(!news.contains(NOTE), "{news}");
    work.lines(answered("t1", &news, "Good."));
    crew.until_idle(GOAL).await;
    crew.leads.open(GOAL).await.unwrap();
    let again = crew.conversation(&chat).await;
    assert!(!note_in(&again));
    crew.stop().await;
}

/// Its lead before is gone and its conversation could not come along: the brief waits too.
#[tokio::test(flavor = "multi_thread")]
async fn opening_a_goal_whose_conversation_stayed_behind_starts_no_turn() {
    let crew = Crew::start(Setup::default()).await;
    crew.add_goal(GOAL);
    crew.core.edit_goal(GOAL, |goal| {
        goal.state = CrewGoalState::Idle;
        goal.session = Some(OLD_SESSION.into());
        goal.lead = Some(cm_model::InstanceId::generate());
    });
    crew.leads.open(GOAL).await.unwrap();
    let opened = crew.goal(GOAL);
    assert!(opened.lead_changes.last().unwrap().context_lost);
    let work = crew.conversation(opened.chat.as_ref().unwrap()).await;
    work.lines(hello());
    crew.until_running(GOAL).await;
    crate::support::settle().await;
    assert!(crate::support::filled(&work).is_empty());
    crew.leads.say(GOAL, "k1", "How far is it?").await.unwrap();
    let brief = entered(&work, "could not come along").await;
    work.lines(crate::support::took("t1", &brief));
    if !brief.contains("How far is it?") {
        entered(&work, "How far is it?").await;
    }
    crew.stop().await;
}
