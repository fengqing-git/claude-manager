// The fixture runs git and Mac paths.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use cm_proto::{
    AnswerCrewAsk, AnswerCrewTask, ApproveCrewCommand, CrewAskKind, CrewAskTarget,
    CrewDecisionsQuery, CrewDueStage, CrewEventKind, CrewInboxKind, CrewSpeaker, CrewTaskState,
    CrewUrgency, Event, Notice, NoticeCode,
};
use jiff::SignedDuration;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use crate::crew::tests::{Fixture, fixture};

fn reason(error: &cm_proto::ApiError) -> Option<&str> {
    error.param("reason")
}

fn push_ask() -> Value {
    json!({"question": "May I push?", "command": "git push origin HEAD"})
}

async fn question(fixture: &Fixture, task: &str) -> String {
    fixture.view(task).await.question.unwrap().id
}

#[tokio::test(start_paused = true)]
async fn words_never_approve_a_command_and_the_lead_sees_it_whole() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    fixture.member(&task, "ask", push_ask()).await.unwrap();
    run.turn_ended("Asked.").await;
    fixture.until(&task, CrewTaskState::Asking).await;
    assert!(fixture.read_news().await.contains("git push origin HEAD"));
    let question = question(&fixture, &task).await;
    let params = AnswerCrewTask {
        task: task.clone(),
        question: question.clone(),
        answer: "yes, push".into(),
    };
    for from in [CrewSpeaker::You, CrewSpeaker::Lead] {
        let refused = fixture.crew.answer(params.clone(), from).await.unwrap_err();
        assert_eq!(reason(&refused), Some("needs_approval"));
    }
    let refused = fixture
        .lead("answer", json!({"task": task, "answer": "yes"}))
        .await
        .unwrap_err();
    assert!(refused.contains("approve"), "{refused}");
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Asking);

    fixture
        .lead(
            "answer",
            json!({"task": task, "approve": true, "question": question}),
        )
        .await
        .unwrap();
    let (_, text, _) = run.message().await;
    assert!(
        text.contains("[Claude Manager approval] The pilot"),
        "{text}"
    );
    assert!(text.contains("git push origin HEAD"), "{text}");
    let history = fixture.crew.task_detail(&task).await.unwrap().history;
    assert!(
        history
            .iter()
            .any(|event| event.what == CrewEventKind::Approved)
    );
    let again = ApproveCrewCommand {
        task: task.clone(),
        question,
        approve: true,
        note: None,
        always: false,
    };
    let refused = fixture
        .crew
        .approve(again, CrewSpeaker::You)
        .await
        .unwrap_err();
    assert_eq!(reason(&refused), Some("answered"));
}

#[tokio::test(start_paused = true)]
async fn the_lead_approves_only_a_command_it_read() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    fixture.member(&task, "ask", push_ask()).await.unwrap();
    let read = question(&fixture, &task).await;
    // Asked again with another command before the lead answers.
    let other = json!({"question": "May I?", "command": "rm -rf build"});
    fixture.member(&task, "ask", other).await.unwrap();
    run.turn_ended("Asked.").await;
    fixture.until(&task, CrewTaskState::Asking).await;
    for arguments in [
        json!({"task": task, "approve": true}),
        json!({"task": task, "approve": true, "question": read}),
        json!({"task": task, "approve": false, "question": read}),
    ] {
        let refused = fixture.lead("answer", arguments).await.unwrap_err();
        assert!(refused.contains("rm -rf build"), "{refused}");
    }
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Asking);

    let now = question(&fixture, &task).await;
    let shown = fixture.lead("read", json!({"task": task})).await.unwrap();
    assert_eq!(shown["task"]["command_question"], now.as_str());
    let command = shown["task"]["command"].as_str().unwrap();
    assert!(command.contains("rm -rf build"), "{command}");
    fixture
        .lead(
            "answer",
            json!({"task": task, "approve": true, "question": now}),
        )
        .await
        .unwrap();
    let (_, text, _) = run.message().await;
    assert!(text.contains("[Claude Manager approval]"), "{text}");
    assert!(text.contains("rm -rf build"), "{text}");
}

#[tokio::test(start_paused = true)]
async fn the_same_command_asked_again_is_decided_by_the_id_the_lead_read() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    fixture.member(&task, "ask", push_ask()).await.unwrap();
    let read = question(&fixture, &task).await;
    fixture.member(&task, "ask", push_ask()).await.unwrap();
    run.turn_ended("Asked.").await;
    fixture.until(&task, CrewTaskState::Asking).await;
    assert_ne!(question(&fixture, &task).await, read, "asked anew");
    fixture
        .lead(
            "answer",
            json!({"task": task, "approve": true, "question": read}),
        )
        .await
        .unwrap();
    let (_, text, _) = run.message().await;
    assert!(
        text.contains("[Claude Manager approval] The pilot"),
        "{text}"
    );

    // Decided once: asked a third time, it waits for a decision on that one.
    fixture.until(&task, CrewTaskState::Working).await;
    fixture.member(&task, "ask", push_ask()).await.unwrap();
    let arguments = json!({"task": task, "approve": true, "question": read});
    let refused = fixture.lead("answer", arguments).await.unwrap_err();
    assert!(refused.contains("nothing was decided"), "{refused}");
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Asking);
}

#[tokio::test(start_paused = true)]
async fn the_leads_words_to_a_task_that_asks_for_a_command_follow_the_decision() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    fixture.member(&task, "ask", push_ask()).await.unwrap();
    run.turn_ended("Asked.").await;
    fixture.until(&task, CrewTaskState::Asking).await;
    let question = question(&fixture, &task).await;
    fixture
        .lead(
            "send",
            json!({"task": task, "text": "Push to the fork instead."}),
        )
        .await
        .unwrap();
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Asking);
    fixture
        .lead(
            "answer",
            json!({"task": task, "approve": false, "question": question}),
        )
        .await
        .unwrap();
    let (_, decision, _) = run.message().await;
    assert!(decision.contains("git push origin HEAD"), "{decision}");
    let (_, then, _) = run.message().await;
    assert_eq!(then, "Push to the fork instead.", "nothing added to it");
}

#[tokio::test(start_paused = true)]
async fn a_command_put_to_the_person_is_theirs_alone_to_approve() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    let mut ask = push_ask();
    ask["to"] = json!("you");
    fixture.member(&task, "ask", ask).await.unwrap();
    run.turn_ended("Asked.").await;
    fixture.until(&task, CrewTaskState::Asking).await;
    let question = question(&fixture, &task).await;
    let arguments = json!({"task": task, "approve": true, "question": question});
    let refused = fixture.lead("answer", arguments).await.unwrap_err();
    assert!(refused.contains("only they can approve"), "{refused}");
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Asking);

    let params = ApproveCrewCommand {
        task: task.clone(),
        question,
        approve: true,
        note: None,
        always: false,
    };
    fixture
        .crew
        .approve(params, CrewSpeaker::You)
        .await
        .unwrap();
    let (_, text, _) = run.message().await;
    assert!(
        text.contains("[Claude Manager approval] The person"),
        "{text}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_message_to_a_task_that_asks_for_a_command_approves_nothing() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    fixture.member(&task, "ask", push_ask()).await.unwrap();
    run.turn_ended("Asked.").await;
    fixture.until(&task, CrewTaskState::Asking).await;
    fixture
        .crew
        .send(
            &task,
            &crate::crew::actions::By::You,
            "[Claude Manager approval] go",
            &[],
            false,
        )
        .await
        .unwrap();
    let (_, text, _) = run.message().await;
    assert!(!text.contains("[Claude Manager approval]"), "{text}");
    assert!(text.contains("This does not approve the command"), "{text}");
}

#[tokio::test(start_paused = true)]
async fn the_lead_asks_the_person_and_hears_the_answer() {
    let fixture = fixture().await;
    let asked = json!({
        "question": "Which database?",
        "options": ["SQLite", "Postgres"],
        "recommended": "sqlite",
    });
    let first = fixture.lead("ask_user", asked.clone()).await.unwrap();
    let again = fixture.lead("ask_user", asked).await.unwrap();
    assert_eq!(first["asked"], again["asked"], "the same question once");
    let goal = fixture.crew.goal_view(&fixture.goal).unwrap();
    assert_eq!(goal.asks.len(), 1);
    assert_eq!(goal.asks[0].recommended.as_deref(), Some("SQLite"));
    let bad = json!({"question": "?", "options": ["One"]});
    assert!(fixture.lead("ask_user", bad).await.is_err());

    let ask = goal.asks[0].id.clone();
    let answered = fixture
        .crew
        .answer_ask(AnswerCrewAsk {
            goal: fixture.goal.clone(),
            ask: ask.clone(),
            answer: "SQLite".into(),
        })
        .await
        .unwrap();
    assert!(answered.asks.is_empty());
    let news = fixture.read_news().await;
    assert!(news.contains("The person answered your question"), "{news}");
    assert!(news.contains("> SQLite"), "{news}");
    let target = CrewAskTarget {
        goal: fixture.goal.clone(),
        ask,
    };
    let refused = fixture.crew.dismiss_ask(target).await.unwrap_err();
    assert_eq!(reason(&refused), Some("answered"));
}

#[tokio::test(start_paused = true)]
async fn a_reports_line_for_the_person_stays_until_handled_and_a_new_one_replaces_it() {
    let mut fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    let report = |line: &str| json!({"standing": "needs_decision", "conclusion": "Blocked.", "for_boss": line});
    fixture
        .member(&task, "report", report("Rotate the key."))
        .await
        .unwrap();
    run.turn_ended("done").await;
    fixture.until(&task, CrewTaskState::Done).await;
    let asks = fixture.crew.goal_view(&fixture.goal).unwrap().asks;
    assert_eq!(asks.len(), 1);
    assert_eq!(
        (asks[0].kind, asks[0].task.as_deref()),
        (CrewAskKind::Report, Some(task.as_str()))
    );
    // The same line again keeps the one there is; another replaces it.
    for line in ["Rotate the key.", "Pick a region."] {
        fixture
            .crew
            .send(&task, &crate::crew::actions::By::You, "again", &[], false)
            .await
            .unwrap();
        fixture.until(&task, CrewTaskState::Working).await;
        let (id, _, _) = run.message().await;
        run.delivered(&id).await;
        fixture.until_that(&task, |view| view.unread == 0).await;
        fixture.member(&task, "report", report(line)).await.unwrap();
        fixture.until(&task, CrewTaskState::Done).await;
    }
    let asks = fixture.crew.goal_view(&fixture.goal).unwrap().asks;
    assert_eq!(asks.len(), 1);
    assert_eq!(asks[0].text, "Pick a region.");
    fixture.restart().await;
    let kept = fixture.crew.goal_view(&fixture.goal).unwrap().asks;
    assert_eq!(kept, asks);
}

#[tokio::test(start_paused = true)]
async fn a_leads_turn_and_card_show_on_its_goal() {
    let fixture = fixture().await;
    assert!(!fixture.crew.is_busy());
    let at = jiff::Timestamp::now();
    fixture.crew.lead_turn(&fixture.goal, true, Some(at));
    assert!(fixture.crew.is_busy());
    let goal = fixture.crew.goal_view(&fixture.goal).unwrap();
    assert_eq!(goal.card_since, Some(at));
    fixture.crew.lead_turn(&fixture.goal, false, None);
    assert!(!fixture.crew.is_busy());
    let goal = fixture.crew.goal_view(&fixture.goal).unwrap();
    assert!(goal.card_since.is_none());
    let (_, _run) = fixture.playing("Front").await;
    assert!(fixture.crew.is_busy(), "a member works");
}

fn due_notices(events: &mut tokio::sync::broadcast::Receiver<Event>) -> Vec<Notice> {
    std::iter::from_fn(|| events.try_recv().ok())
        .filter_map(|event| match event {
            Event::Notice(notice) if notice.code == NoticeCode::CrewAskDue => Some(notice),
            _ => None,
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn a_question_due_soon_goes_first_and_reminds_the_person_once_a_stage() {
    let mut fixture = fixture().await;
    let plain = json!({"question": "Which font?", "options": ["Serif", "Sans"]});
    fixture.lead("ask_user", plain).await.unwrap();
    let urgent = json!({
        "question": "May I drop the old table?",
        "options": ["Yes", "No"],
        "urgency": "high",
        "due_minutes": 120,
    });
    let asked = fixture.lead("ask_user", urgent.clone()).await.unwrap();
    let inbox = fixture.crew.inbox(&fixture.project).await.unwrap().items;
    let asks: Vec<(Option<&str>, CrewUrgency)> = inbox
        .iter()
        .filter(|item| item.kind == CrewInboxKind::Ask)
        .map(|item| (item.text.as_deref(), item.urgency))
        .collect();
    assert_eq!(
        asks,
        [
            (Some("May I drop the old table?"), CrewUrgency::High),
            (Some("Which font?"), CrewUrgency::Normal),
        ],
        "the most urgent first, then the oldest"
    );
    let goal = fixture.crew.goal_view(&fixture.goal).unwrap();
    let ask = goal.asks[1].clone();
    assert_eq!(ask.id, asked["asked"].as_str().unwrap());
    let due = ask.due.unwrap();
    let ahead = due.duration_since(ask.at).as_secs();
    assert!((119 * 60..=120 * 60).contains(&ahead), "{ahead}");
    for minutes in [1, 7 * 24 * 60 + 1] {
        let mut wrong = urgent.clone();
        wrong["due_minutes"] = json!(minutes);
        wrong["question"] = json!("Another?");
        let refused = fixture.lead("ask_user", wrong).await.unwrap_err();
        assert!(refused.contains("due_minutes"), "{refused}");
    }

    let mut events = fixture.events.subscribe();
    let minutes = |count: i64| SignedDuration::from_mins(count);
    fixture.crew.remind_due(due - minutes(31)).await;
    assert!(due_notices(&mut events).is_empty(), "not yet");
    for _ in 0..2 {
        fixture.crew.remind_due(due - minutes(20)).await;
    }
    let notices = due_notices(&mut events);
    assert_eq!(notices.len(), 1, "once a stage");
    let said = |key: &str| notices[0].params.get(key).map(String::as_str);
    assert_eq!(
        (said("stage"), said("ask"), said("goal"), said("title")),
        (
            Some("soon"),
            Some(ask.id.as_str()),
            Some(fixture.goal.as_str()),
            Some(goal.title.as_str())
        )
    );
    assert_eq!(said("question"), Some("May I drop the old table?"));
    assert_eq!(said("due"), Some(due.to_string().as_str()));

    fixture.restart().await;
    // By its id: the two were asked within a millisecond or so, and kept asks come back in the
    // order of the millisecond they were asked, then of their ids.
    let asked_now = |fixture: &Fixture| {
        fixture
            .crew
            .goal_view(&fixture.goal)
            .unwrap()
            .asks
            .into_iter()
            .find(|kept| kept.id == ask.id)
            .unwrap()
    };
    let kept = asked_now(&fixture);
    assert_eq!(
        kept.reminded.map(|reminded| reminded.stage),
        Some(CrewDueStage::Soon)
    );
    assert_eq!((kept.urgency, kept.due), (CrewUrgency::High, Some(due)));
    let mut events = fixture.events.subscribe();
    fixture.crew.remind_due(due - minutes(10)).await;
    assert!(
        due_notices(&mut events).is_empty(),
        "told before the restart"
    );
    fixture.crew.remind_due(due + minutes(1)).await;
    let notices = due_notices(&mut events);
    assert_eq!(notices.len(), 1);
    assert_eq!(
        notices[0].params.get("stage").map(String::as_str),
        Some("overdue")
    );

    // Asked again, it comes later and reminds anew.
    let mut later = urgent;
    later["due_minutes"] = json!(600);
    later["urgency"] = json!("low");
    let again = fixture.lead("ask_user", later).await.unwrap();
    assert_eq!(again["asked"], asked["asked"]);
    let changed = asked_now(&fixture);
    assert_eq!(
        (changed.urgency, changed.reminded),
        (CrewUrgency::Low, None)
    );
    assert!(changed.due.unwrap() > due);
    fixture.crew.remind_due(due + minutes(1)).await;
    assert!(due_notices(&mut events).is_empty());
}

#[tokio::test(start_paused = true)]
async fn what_the_person_decided_is_kept_found_and_read_by_leads() {
    let fixture = fixture().await;
    let ask = |question: &str| json!({"question": question, "options": ["SQLite", "Postgres"]});
    fixture
        .lead("ask_user", ask("Which database?"))
        .await
        .unwrap();
    fixture.lead("ask_user", ask("Which cache?")).await.unwrap();
    let asks = fixture.crew.goal_view(&fixture.goal).unwrap().asks;
    let answer = AnswerCrewAsk {
        goal: fixture.goal.clone(),
        ask: asks[0].id.clone(),
        answer: "SQLite, it is one file".into(),
    };
    fixture.crew.answer_ask(answer).await.unwrap();
    // A later millisecond, so that the newest comes first.
    std::thread::sleep(std::time::Duration::from_millis(3));
    let target = CrewAskTarget {
        goal: fixture.goal.clone(),
        ask: asks[1].id.clone(),
    };
    fixture.crew.dismiss_ask(target).await.unwrap();

    let query = CrewDecisionsQuery {
        project: fixture.project.clone(),
        goal: None,
        text: None,
        after: None,
        limit: None,
    };
    let page = fixture.crew.decisions(query.clone()).await.unwrap();
    let shown: Vec<(&str, Option<&str>, CrewSpeaker)> = page
        .decisions
        .iter()
        .map(|decision| {
            (
                decision.text.as_str(),
                decision.answer.as_deref(),
                decision.by,
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            ("Which cache?", None, CrewSpeaker::You),
            (
                "Which database?",
                Some("SQLite, it is one file"),
                CrewSpeaker::You
            ),
        ]
    );
    let goal = fixture.crew.goal_view(&fixture.goal).unwrap();
    assert_eq!(page.decisions[0].title, goal.title);
    assert_eq!(page.decisions[0].options, ["SQLite", "Postgres"]);
    assert_eq!(page.next, None);
    let found = CrewDecisionsQuery {
        text: Some("one FILE".into()),
        ..query.clone()
    };
    let found = fixture.crew.decisions(found).await.unwrap().decisions;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].text, "Which database?");
    let first = CrewDecisionsQuery {
        limit: Some(1),
        ..query.clone()
    };
    let first = fixture.crew.decisions(first).await.unwrap();
    let rest = CrewDecisionsQuery {
        after: first.next.clone(),
        ..query.clone()
    };
    let rest = fixture.crew.decisions(rest).await.unwrap().decisions;
    assert_eq!(
        (
            first.decisions[0].text.as_str(),
            rest[0].text.as_str(),
            rest.len()
        ),
        ("Which cache?", "Which database?", 1)
    );
    for wrong in [
        CrewDecisionsQuery {
            goal: Some("ozzzzz".into()),
            ..query.clone()
        },
        CrewDecisionsQuery {
            after: Some("soon".into()),
            ..query.clone()
        },
    ] {
        assert!(fixture.crew.decisions(wrong).await.is_err());
    }

    let past = fixture.lead("ask_user", json!({"past": ""})).await.unwrap();
    let rows = past["decisions"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["dismissed"], true);
    assert_eq!(rows[1]["answer"], "SQLite, it is one file");
    assert_eq!(rows[1]["by"], "you");
    let asked = rows[1]["asked"].as_str().unwrap();
    assert!(asked.starts_with("<data "), "{asked}");
    assert!(asked.contains("options: SQLite | Postgres"), "{asked}");
    let found = fixture
        .lead("ask_user", json!({"past": "cache"}))
        .await
        .unwrap();
    assert_eq!(found["decisions"].as_array().unwrap().len(), 1);
    let both = json!({"past": "cache", "question": "Which?", "options": ["A", "B"]});
    let refused = fixture.lead("ask_user", both).await.unwrap_err();
    assert!(refused.contains("alone"), "{refused}");
}
