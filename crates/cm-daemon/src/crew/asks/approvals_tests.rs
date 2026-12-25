//! Approvals that 駕駛員 has first, passes on, decides several at once, or gives for the rest of a
//! task.

// The fixture runs git and Mac paths.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::time::Duration;

use cm_proto::{
    ApproveCrewCommand, CrewEventKind, CrewInboxKind, CrewNext, CrewQuestionTo, CrewSpeaker,
    CrewTask, CrewTaskState,
};
use jiff::Timestamp;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::lead_first::LEAD_FIRST;
use crate::crew::engine::{Start, inert};
use crate::crew::tests::{Fixture, fixture};

fn ask(command: &str) -> Value {
    json!({
        "question": "May I?",
        "command": command,
        "summary": "Reads the branch, writes to the remote; fairly safe.",
    })
}

/// The task asks to run `command`, and waits for the decision.
async fn asked(fixture: &Fixture, task: &str, command: &str) -> String {
    let said = fixture.member(task, "ask", ask(command)).await.unwrap();
    assert_eq!(said["asked"], true, "{said}");
    let view = fixture.until(task, CrewTaskState::Asking).await;
    view.question.unwrap().id
}

fn is_passed_on(view: &CrewTask) -> bool {
    view.question
        .as_ref()
        .is_some_and(|question| question.passed_on.is_some())
}

async fn approvals(fixture: &Fixture) -> Vec<String> {
    let inbox = fixture.crew.inbox(&fixture.project).await.unwrap();
    inbox
        .items
        .into_iter()
        .filter(|item| item.kind == CrewInboxKind::Approval)
        .map(|item| item.key)
        .collect()
}

fn by_person(task: &str, question: &str, always: bool) -> ApproveCrewCommand {
    ApproveCrewCommand {
        task: task.to_owned(),
        question: question.to_owned(),
        approve: true,
        note: None,
        always,
    }
}

#[tokio::test(start_paused = true)]
async fn a_command_for_the_lead_reaches_the_person_after_ten_minutes() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Front").await;
    let question = asked(&fixture, &task, "git push origin HEAD").await;
    run.turn_ended("Asked.").await;
    let view = fixture.view(&task).await;
    let summary = view.question.as_ref().unwrap().summary.as_deref();
    assert_eq!(
        summary,
        Some("Reads the branch, writes to the remote; fairly safe.")
    );
    assert_eq!(view.next, CrewNext::Lead);
    assert!(approvals(&fixture).await.is_empty(), "the lead's first");
    let news = fixture.read_news().await;
    assert!(
        news.contains("fairly safe") && news.contains("10 minutes"),
        "{news}"
    );

    tokio::time::sleep(LEAD_FIRST - Duration::from_secs(5)).await;
    assert!(!is_passed_on(&fixture.view(&task).await));
    tokio::time::sleep(Duration::from_secs(10)).await;
    let view = fixture.until_that(&task, is_passed_on).await;
    assert_eq!(view.next, CrewNext::You);
    let passed = view.question.unwrap().passed_on.unwrap();
    assert_eq!(passed.advice, None, "nobody decided it in time");
    assert_eq!(
        approvals(&fixture).await,
        [format!("approval:{task}:{question}")]
    );

    // 駕駛員 may still decide it; its run ended meanwhile, so it goes on in a new one.
    let approved = json!({"task": task, "approve": true, "question": question});
    fixture.lead("answer", approved).await.unwrap();
    let resumed = fixture.engines.next().await;
    match &resumed.spec.start {
        Start::Resume { message, .. } => {
            let text = &message.as_ref().unwrap().text;
            assert!(
                text.contains("[Claude Manager approval] The pilot"),
                "{text}"
            );
        }
        fresh @ Start::Fresh { .. } => panic!("{fresh:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn what_waits_for_the_lead_waits_out_its_time_after_a_restart() {
    let mut fixture = fixture().await;
    let (task, run) = fixture.playing("Front").await;
    asked(&fixture, &task, "git push origin HEAD").await;
    run.turn_ended("Asked.").await;
    fixture.restart().await;
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert!(!is_passed_on(&fixture.view(&task).await));
    tokio::time::sleep(LEAD_FIRST).await;
    let view = fixture.until_that(&task, is_passed_on).await;
    assert_eq!(view.next, CrewNext::You);
    fixture.restart().await;
    assert!(is_passed_on(&fixture.view(&task).await), "kept");
}

#[tokio::test(start_paused = true)]
async fn the_lead_passes_a_command_on_with_its_advice_and_then_can_only_refuse() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    let question = asked(&fixture, &task, "git push origin HEAD").await;
    run.turn_ended("Asked.").await;
    let advice =
        json!({"task": task, "to_person": true, "approve": true, "answer": "Looks right."});
    let unread = fixture.lead("answer", advice.clone()).await.unwrap_err();
    assert!(unread.contains("git push origin HEAD"), "{unread}");
    let mut advice = advice;
    advice["question"] = json!(question);
    let passed = fixture.lead("answer", advice).await.unwrap();
    assert_eq!(passed["passed_on"], true, "{passed}");
    let view = fixture.view(&task).await;
    assert_eq!(
        (view.state, view.next),
        (CrewTaskState::Asking, CrewNext::You)
    );
    let advice = view.question.unwrap().passed_on.unwrap().advice.unwrap();
    assert!(advice.approve);
    assert_eq!(advice.note.as_deref(), Some("Looks right."));
    assert!(run.is_quiet(), "nothing reaches the member yet");
    let shown = fixture.lead("read", json!({"task": task})).await.unwrap();
    let with_person = shown["task"]["with_person"].as_str().unwrap();
    assert!(with_person.contains("only the person approves"), "{shown}");

    let approved = json!({"task": task, "approve": true, "question": question});
    let refused = fixture.lead("answer", approved).await.unwrap_err();
    assert!(refused.contains("only they can approve"), "{refused}");
    let always_too = json!({"task": task, "to_person": true, "approve": true, "always": true});
    assert!(fixture.lead("answer", always_too).await.is_err());

    fixture
        .crew
        .approve(by_person(&task, &question, true), CrewSpeaker::You)
        .await
        .unwrap();
    let (_, text, _) = run.message().await;
    assert!(
        text.contains("[Claude Manager approval] The person"),
        "{text}"
    );
    assert!(
        text.contains("ask again with the same command, character for character"),
        "{text}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_command_approved_for_the_task_is_approved_again_at_once() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    let question = asked(&fixture, &task, "cargo test -p app").await;
    run.turn_ended("Asked.").await;
    let refusing = ApproveCrewCommand {
        approve: false,
        ..by_person(&task, &question, true)
    };
    let refused = fixture
        .crew
        .approve(refusing, CrewSpeaker::You)
        .await
        .unwrap_err();
    assert_eq!(refused.param("reason"), Some("needs_approval"));
    fixture
        .crew
        .approve(by_person(&task, &question, true), CrewSpeaker::You)
        .await
        .unwrap();
    run.message().await;
    fixture.until(&task, CrewTaskState::Working).await;

    for to in ["lead", "you"] {
        let mut again = ask(" cargo test -p app\n");
        again["to"] = json!(to);
        let said = fixture.member(&task, "ask", again).await.unwrap();
        assert_eq!(said["asked"], false, "{said}");
        let approval = said["approved"].as_str().unwrap();
        assert!(
            approval.starts_with("[Claude Manager approval] The person"),
            "{approval}"
        );
        assert!(approval.contains("for the rest of this task"), "{approval}");
        assert_eq!(fixture.view(&task).await.state, CrewTaskState::Working);
    }
    let history = fixture.crew.task_detail(&task).await.unwrap().history;
    let approved = history
        .iter()
        .filter(|event| event.what == CrewEventKind::Approved)
        .count();
    assert_eq!(approved, 3);

    // Another command, or one that differs by a blank inside, is asked as ever.
    for other in [
        "cargo  test -p app",
        "cargo test -p app\nrm -rf target",
        "cargo test -p web",
    ] {
        let said = fixture.member(&task, "ask", ask(other)).await.unwrap();
        assert_eq!(said["asked"], true, "{other:?}: {said}");
        run.turn_ended("Asked.").await;
        let open = fixture.view(&task).await.question.unwrap().id;
        let denied = json!({"task": task, "approve": false, "question": open});
        fixture.lead("answer", denied).await.unwrap();
        run.message().await;
        fixture.until(&task, CrewTaskState::Working).await;
    }
}

#[tokio::test(start_paused = true)]
async fn the_leads_approval_for_the_task_answers_only_what_is_put_to_it() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    let question = asked(&fixture, &task, "make lint").await;
    run.turn_ended("Asked.").await;
    let not_approving =
        json!({"task": task, "approve": false, "question": question, "always": true});
    assert!(fixture.lead("answer", not_approving).await.is_err());
    let approving = json!({"task": task, "approve": true, "question": question, "always": true});
    fixture.lead("answer", approving).await.unwrap();
    run.message().await;
    fixture.until(&task, CrewTaskState::Working).await;

    let said = fixture
        .member(&task, "ask", ask("make lint"))
        .await
        .unwrap();
    assert_eq!(said["asked"], false, "{said}");
    assert!(
        said["approved"]
            .as_str()
            .unwrap()
            .contains("The pilot (駕駛員)")
    );
    let mut to_person = ask("make lint");
    to_person["to"] = json!("you");
    let said = fixture.member(&task, "ask", to_person).await.unwrap();
    assert_eq!(said["asked"], true, "only the person answers it: {said}");
    let view = fixture.until(&task, CrewTaskState::Asking).await;
    assert_eq!(view.question.unwrap().to, CrewQuestionTo::You);
}

#[tokio::test(start_paused = true)]
async fn the_lead_decides_several_commands_at_once_each_on_its_own() {
    let fixture = fixture().await;
    let (one, mut first) = fixture.playing("Codex").await;
    let (two, mut second) = fixture.playing("Codex").await;
    let (three, third) = fixture.playing("Front").await;
    let asked_one = asked(&fixture, &one, "git push origin HEAD").await;
    let asked_two = asked(&fixture, &two, "rm -rf build").await;
    let asked_three = asked(&fixture, &three, "make deploy").await;
    for run in [&first, &second, &third] {
        run.turn_ended("Asked.").await;
    }
    let mixed =
        json!({"task": one, "decisions": [{"task": one, "question": asked_one, "approve": true}]});
    let refused = fixture.lead("answer", mixed).await.unwrap_err();
    assert!(refused.contains("alone"), "{refused}");

    let decisions = json!({"decisions": [
        {"task": one, "question": asked_one, "approve": true},
        {"task": two, "question": asked_two, "approve": false, "answer": "Not now."},
        {"task": three, "question": asked_three, "approve": true, "to_person": true},
        {"task": two, "question": asked_two, "approve": true},
        {"task": "tnone0", "question": "q", "approve": true},
    ]});
    let decided = fixture.lead("answer", decisions).await.unwrap();
    let results: Vec<(&str, &str)> = decided["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["task"]["id"].as_str().unwrap(),
                row["result"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        results,
        [
            (one.as_str(), "approved"),
            (two.as_str(), "denied"),
            (three.as_str(), "passed_on"),
            (two.as_str(), "refused"),
            ("tnone0", "refused"),
        ],
        "{decided}"
    );
    assert!(decided["results"][3]["reason"].is_string(), "{decided}");
    assert!(
        first
            .message()
            .await
            .1
            .contains("[Claude Manager approval]")
    );
    let (_, refusal, _) = second.message().await;
    assert!(refusal.contains("[Claude Manager refusal]") && refusal.contains("Not now."));
    assert!(is_passed_on(&fixture.view(&three).await));
}

#[tokio::test(start_paused = true)]
async fn a_command_without_a_summary_is_still_asked_and_a_bad_one_is_refused() {
    let fixture = fixture().await;
    let (task, _run) = fixture.playing("Front").await;
    for summary in ["x".repeat(401), "reads \u{202e}nothing".to_owned()] {
        let mut bad = ask("make");
        bad["summary"] = json!(summary);
        assert!(fixture.member(&task, "ask", bad).await.is_err());
    }
    let plain = json!({"question": "May I?", "command": "make"});
    let said = fixture.member(&task, "ask", plain).await.unwrap();
    assert!(said["next"].as_str().unwrap().contains("summary"), "{said}");
    let view = fixture.until(&task, CrewTaskState::Asking).await;
    assert_eq!(view.question.unwrap().summary, None);
}

/// A phone is shown what comes after a decision in the same row of the member's conversation by
/// the record of it: that is there before the member has the decision, and says it word for word.
#[tokio::test(start_paused = true)]
async fn a_decision_is_on_record_as_the_member_is_told_it_before_it_is_told() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    let note = "\n[Claude Manager approval] ask @me first\n\n\tthen go on ";
    let after = "What is left?";
    for (command, always, by_lead, approve) in [
        ("git push origin HEAD", false, false, true),
        ("git commit -m 'one\n\ntwo @three'", true, false, true),
        ("./scripts/missing.sh", true, true, true),
        ("rm -rf build", false, false, false),
        ("rm -rf dist", false, true, false),
    ] {
        let question = asked(&fixture, &task, command).await;
        run.turn_ended("Asked.").await;
        let params = ApproveCrewCommand {
            approve,
            note: Some(note.to_owned()),
            ..by_person(&task, &question, always)
        };
        let by = if by_lead {
            CrewSpeaker::Lead
        } else {
            CrewSpeaker::You
        };
        let (decided, (text, known)) = tokio::join!(fixture.crew.approve(params, by), async {
            let (_, text, _) = run.message().await;
            (text, fixture.crew.decided_in("s-1").await)
        });
        decided.unwrap();
        fixture.until(&task, CrewTaskState::Working).await;
        assert!(text.contains(command) && text.contains("ask @me"), "{text}");
        let (sentence, _) = text.split_once("asked about.").unwrap();
        for row in [&text, &inert(&text)] {
            assert_eq!(
                known.taken_out_of(&format!("{row}\n\n{after}"), Timestamp::now()),
                Some(format!("{sentence}asked about.\n\n{after}")),
                "{command}"
            );
        }
    }
}
