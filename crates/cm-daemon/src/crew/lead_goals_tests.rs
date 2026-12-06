// The fixture runs git and Mac paths.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use cm_proto::{
    AddCrewMember, AnswerCrewAsk, CrewAskKind, CrewAskTarget, CrewInboxKind, CrewTaskState,
    NewCrewMember, SendCrewGoal, StartCrewGoal, TeamMemberRef, UpdateCrewGoal, UpdateCrewProject,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use crate::crew::lead_port::CrewForLead;
use crate::crew::tests::{Fixture, card, fixture};

async fn open(fixture: &Fixture, title: &str) -> Result<String, String> {
    let brief = format!("Do {title}.\nWith tests.");
    let opened = fixture
        .lead("goals", json!({"title": title, "brief": brief}))
        .await?;
    Ok(opened["goal"]["id"].as_str().unwrap().to_owned())
}

fn notices(fixture: &Fixture, goal: &str) -> Vec<String> {
    let goal = fixture.crew.goal_view(goal).unwrap();
    let notices = goal
        .asks
        .iter()
        .filter(|ask| ask.kind == CrewAskKind::NewGoal);
    notices.map(|ask| ask.text.clone()).collect()
}

async fn settings(fixture: &Fixture, is_on: Option<bool>, most: Option<u32>) {
    fixture
        .crew
        .update_project(UpdateCrewProject {
            project: fixture.project.clone(),
            leads_open_goals: is_on,
            max_open_goals: most,
            ..UpdateCrewProject::default()
        })
        .await
        .unwrap();
}

/// A task of the goal that waits for another, so it does not start.
async fn waiting(fixture: &Fixture) -> String {
    let (first, _run) = fixture.playing("Front").await;
    let task = fixture
        .start_with("Codex", json!({"depends_on": [first]}))
        .await;
    fixture.until(&task, CrewTaskState::Waiting).await;
    task
}

#[tokio::test]
async fn a_lead_opens_a_goal_and_the_person_is_told() {
    let fixture = fixture().await;
    let id = open(&fixture, "Login form").await.unwrap();

    let goal = fixture.crew.goal_view(&id).unwrap();
    let own = fixture.crew.goal_view(&fixture.goal).unwrap();
    assert_eq!(
        (goal.title.as_str(), &goal.project, &goal.folder),
        ("Login form", &own.project, &own.folder)
    );
    assert_eq!(notices(&fixture, &id), vec![own.title.clone()]);
    let firsts = fixture.leads.firsts.lock().unwrap().clone();
    let (_, first) = firsts.iter().find(|(goal, _)| *goal == id).unwrap();
    assert!(
        first.starts_with(&format!("[Lead of goal “{}” ({})", own.title, own.id)),
        "{first}"
    );
    assert!(
        first.ends_with("\n\nDo Login form.\nWith tests."),
        "{first}"
    );
    assert!(
        fixture
            .leads
            .asked
            .lock()
            .unwrap()
            .contains(&format!("start {id}"))
    );

    let inbox = fixture.crew.inbox(&fixture.project).await.unwrap();
    let item = inbox
        .items
        .iter()
        .find(|item| item.kind == CrewInboxKind::NewGoal)
        .unwrap();
    assert_eq!(item.goal.as_deref(), Some(id.as_str()));
    assert_eq!(item.title.as_deref(), Some("Login form"));
    assert_eq!(item.text.as_deref(), Some(own.title.as_str()));
}

#[tokio::test]
async fn a_lead_opens_none_once_the_person_said_no_or_enough_are_open() {
    let fixture = fixture().await;
    settings(&fixture, Some(false), None).await;
    let refused = open(&fixture, "Login form").await.unwrap_err();
    assert!(refused.contains("turned off"), "{refused}");
    let listed = fixture.lead("goals", json!({})).await.unwrap();
    assert_eq!(listed["may_open"], false);

    settings(&fixture, Some(true), Some(2)).await;
    open(&fixture, "Login form").await.unwrap();
    let refused = open(&fixture, "Sign-up").await.unwrap_err();
    assert!(refused.contains("2 goals open"), "{refused}");
    let listed = fixture.lead("goals", json!({})).await.unwrap();
    assert_eq!((&listed["open"], &listed["most"]), (&json!(2), &json!(2)));
    assert_eq!(listed["may_open"], false);

    // The person's own goals are not held to it.
    fixture
        .crew
        .start_goal(StartCrewGoal {
            project: fixture.project.clone(),
            text: "Sign-up".into(),
            images: Vec::new(),
            folder: None,
            lead: None,
        })
        .await
        .unwrap();
    let project = fixture.crew.project(&fixture.project).unwrap().view;
    assert_eq!(
        (project.leads_open_goals, project.max_open_goals),
        (true, 2)
    );
}

#[tokio::test]
async fn the_person_sets_whether_leads_open_goals_and_how_many() {
    let mut fixture = fixture().await;
    for most in [0, 101] {
        let refused = fixture
            .crew
            .update_project(UpdateCrewProject {
                project: fixture.project.clone(),
                max_open_goals: Some(most),
                ..UpdateCrewProject::default()
            })
            .await
            .unwrap_err();
        assert_eq!(refused.param("reason"), Some("range"), "{most}");
    }
    let view = |fixture: &Fixture| {
        let view = fixture.crew.project(&fixture.project).unwrap().view;
        (view.leads_open_goals, view.max_open_goals)
    };
    assert_eq!(view(&fixture), (true, 12));
    settings(&fixture, Some(false), Some(3)).await;
    fixture.restart().await;
    assert_eq!(view(&fixture), (false, 3));
    settings(&fixture, Some(true), Some(12)).await;
    fixture.restart().await;
    assert_eq!(view(&fixture), (true, 12));
}

#[tokio::test]
async fn what_a_lead_gives_a_new_goal_is_checked() {
    let fixture = fixture().await;
    let tried = |arguments: Value| fixture.lead("goals", arguments);
    for (arguments, words) in [
        (json!({"title": "Login"}), "title and brief"),
        (json!({"brief": "Do it."}), "title and brief"),
        (json!({"lead": "Boss"}), "title and brief"),
        (json!({"title": " ", "brief": "Do it."}), "title"),
        (json!({"title": "Login", "brief": "  "}), "brief"),
        (
            json!({"title": "Login", "brief": "-----BEGIN RSA PRIVATE KEY-----"}),
            "key, token or password",
        ),
        (
            json!({"title": "Login", "brief": "Do it.", "lead": "Front"}),
            "no lead card",
        ),
        (
            json!({"title": "Login", "brief": "Do it.", "lead": "Nobody"}),
            "no lead card",
        ),
        (
            json!({"title": "Login", "brief": "Do it.", "more": 1}),
            "more",
        ),
    ] {
        let refused = tried(arguments.clone()).await.unwrap_err();
        assert!(refused.contains(words), "{arguments}: {refused}");
    }
    assert_eq!(fixture.crew.goals(&fixture.project).unwrap().len(), 1);
}

#[tokio::test]
async fn a_new_goal_is_led_by_the_card_of_the_lead_that_opened_it_unless_it_names_one() {
    let fixture = fixture().await;
    let boss = TeamMemberRef::Account(fixture.account());
    let first = {
        let project = fixture.crew.project(&fixture.project).unwrap();
        let mut cards = project.view.members.iter();
        cards
            .find(|card| card.is_lead && card.worker == boss)
            .unwrap()
            .id
            .clone()
    };
    let second = fixture
        .crew
        .add_member(AddCrewMember {
            project: fixture.project.clone(),
            member: NewCrewMember {
                is_lead: true,
                ..card("Reviewer", TeamMemberRef::Account(fixture.other), 1)
            },
        })
        .await
        .unwrap();
    let second = second.members.iter().find(|card| card.name == "Reviewer");
    let second = second.unwrap().id.clone();
    let wanted = |goal: &str| fixture.crew.state().goals[goal].wanted.clone();
    fixture
        .crew
        .state()
        .goals
        .get_mut(&fixture.goal)
        .unwrap()
        .lead = Some(fixture.account());

    let id = open(&fixture, "Login form").await.unwrap();
    assert_eq!(wanted(&id), Some(first));
    let named = fixture
        .lead(
            "goals",
            json!({"title": "Sign-up", "brief": "Do it.", "lead": "reviewer"}),
        )
        .await
        .unwrap();
    assert_eq!(wanted(named["goal"]["id"].as_str().unwrap()), Some(second));
    assert_eq!(named["goal"]["lead"], "Reviewer");
}

#[tokio::test]
async fn the_person_knows_of_a_new_goal_once_they_change_it_or_speak_to_it() {
    let fixture = fixture().await;
    let renamed = open(&fixture, "Login form").await.unwrap();
    fixture
        .crew
        .update_goal(UpdateCrewGoal {
            goal: renamed.clone(),
            title: Some("Login".into()),
            is_archived: None,
        })
        .await
        .unwrap();
    assert_eq!(notices(&fixture, &renamed), Vec::<String>::new());

    let spoken = open(&fixture, "Sign-up").await.unwrap();
    fixture
        .crew
        .send_goal(SendCrewGoal {
            goal: spoken.clone(),
            key: "k1".into(),
            text: "Use the old form.".into(),
            images: Vec::new(),
        })
        .await
        .unwrap();
    assert_eq!(notices(&fixture, &spoken), Vec::<String>::new());

    // Typed into its conversation, as the lead step tells it.
    let typed = open(&fixture, "Settings").await.unwrap();
    CrewForLead::person_spoke(fixture.crew.as_ref(), &typed, jiff::Timestamp::now());
    for _ in 0..2000 {
        if notices(&fixture, &typed).is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert_eq!(notices(&fixture, &typed), Vec::<String>::new());

    let told = open(&fixture, "Profile").await.unwrap();
    let ask = fixture.crew.goal_view(&told).unwrap().asks[0].id.clone();
    let answered = fixture
        .crew
        .answer_ask(AnswerCrewAsk {
            goal: told.clone(),
            ask: ask.clone(),
            answer: "fine".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(answered.param("reason"), Some("notice"));
    fixture
        .crew
        .dismiss_ask(CrewAskTarget {
            goal: told.clone(),
            ask,
        })
        .await
        .unwrap();
    assert_eq!(notices(&fixture, &told), Vec::<String>::new());
    assert_eq!(fixture.crew.news_for(&told).map(|news| news.text), None);
}

#[tokio::test]
async fn goals_lists_the_open_goals_of_the_project() {
    let fixture = fixture().await;
    let boss = TeamMemberRef::Account(fixture.account());
    let name = {
        let project = fixture.crew.project(&fixture.project).unwrap();
        let mut cards = project.view.members.iter();
        let card = cards.find(|card| card.is_lead && card.worker == boss);
        card.unwrap().name.clone()
    };
    fixture
        .crew
        .state()
        .goals
        .get_mut(&fixture.goal)
        .unwrap()
        .lead = Some(fixture.account());
    let opened = open(&fixture, "Login form").await.unwrap();
    let archived = open(&fixture, "Old").await.unwrap();
    fixture
        .crew
        .update_goal(UpdateCrewGoal {
            goal: archived.clone(),
            title: None,
            is_archived: Some(true),
        })
        .await
        .unwrap();

    let listed = fixture.lead("goals", json!({})).await.unwrap();
    let rows = listed["goals"].as_array().unwrap();
    let ids: Vec<&str> = rows.iter().map(|row| row["id"].as_str().unwrap()).collect();
    assert_eq!(ids.len(), 2, "{listed}");
    assert!(ids.contains(&opened.as_str()) && !ids.contains(&archived.as_str()));
    let own = rows.iter().find(|row| row["id"] == fixture.goal).unwrap();
    assert_eq!(own["yours"], true);
    let new = rows
        .iter()
        .find(|row| row["id"] == opened.as_str())
        .unwrap();
    let lead = json!(name);
    assert_eq!((&own["lead"], &new["lead"]), (&lead, &lead));
    assert_eq!(new.get("yours"), None);
    assert_eq!((&listed["open"], &listed["most"]), (&json!(2), &json!(12)));
    assert_eq!(listed["may_open"], true);
    assert!(listed["next"].as_str().unwrap().contains("move"));
}

#[tokio::test]
async fn a_task_not_under_way_moves_to_another_goal_whose_lead_hears_of_it() {
    let fixture = fixture().await;
    let to = open(&fixture, "Login form").await.unwrap();
    let task = waiting(&fixture).await;

    let moved = fixture
        .lead("move", json!({"task": task, "goal": to}))
        .await
        .unwrap();
    assert_eq!(moved["task"]["id"], task.as_str(), "{moved}");
    assert_eq!(fixture.view(&task).await.goal, to);
    let kept = fixture
        .store
        .call({
            let task = task.clone();
            move |store| store.crew_task(&task)
        })
        .await
        .unwrap()
        .unwrap();
    assert_eq!(kept.goal, to);
    let news = fixture.crew.news_for(&to).unwrap().text;
    assert!(
        news.contains("moved these tasks to this goal") && news.contains(&task),
        "{news}"
    );
    let refused = fixture
        .lead("send", json!({"task": task, "text": "Go on."}))
        .await
        .unwrap_err();
    assert!(refused.contains("another goal"), "{refused}");
}

#[tokio::test]
async fn move_to_a_goal_refuses_what_cannot_go_along() {
    let fixture = fixture().await;
    let to = open(&fixture, "Login form").await.unwrap();
    let (working, _run) = fixture.playing("Front").await;
    let tried = |arguments: Value| fixture.lead("move", arguments);

    for (arguments, words) in [
        (json!({"task": working, "goal": to}), "stop it first"),
        (
            json!({"task": working, "goal": to, "member": "Codex"}),
            "not both",
        ),
        (json!({"task": working}), "give member, or goal"),
        (json!({"task": working, "goal": "onone1"}), "no such goal"),
        (
            json!({"task": working, "goal": fixture.goal}),
            "in that goal already",
        ),
    ] {
        let refused = tried(arguments.clone()).await.unwrap_err();
        assert!(refused.contains(words), "{arguments}: {refused}");
    }

    let archived = open(&fixture, "Old").await.unwrap();
    fixture
        .crew
        .update_goal(UpdateCrewGoal {
            goal: archived.clone(),
            title: None,
            is_archived: Some(true),
        })
        .await
        .unwrap();
    let refused = tried(json!({"task": working, "goal": archived}))
        .await
        .unwrap_err();
    assert!(refused.contains("archived"), "{refused}");

    fixture
        .lead("stop", json!({"task": working}))
        .await
        .unwrap();
    fixture.until(&working, CrewTaskState::Stopped).await;
    fixture
        .places
        .unlanded
        .lock()
        .unwrap()
        .push(working.clone());
    let refused = tried(json!({"task": working, "goal": to}))
        .await
        .unwrap_err();
    assert!(refused.contains("has not landed"), "{refused}");
    assert_eq!(fixture.view(&working).await.goal, fixture.goal);

    fixture.places.unlanded.lock().unwrap().clear();
    let other = waiting(&fixture).await;
    let moved = tried(json!({"tasks": [working, other, "tnone1"], "goal": to}))
        .await
        .unwrap();
    let results = moved["results"].as_array().unwrap();
    assert_eq!(results.len(), 3, "{moved}");
    assert!(results[2]["error"].as_str().unwrap().contains("no task"));
    for task in [&working, &other] {
        assert_eq!(fixture.view(task).await.goal, to);
    }
    let news = fixture.crew.news_for(&to).unwrap().text;
    assert!(news.contains(&working) && news.contains(&other), "{news}");
}
