//! The work-order tools through the scripted helper Linux: tasks named `T-0001` everywhere,
//! what reading them shows, and what create_tasks refuses before anything is queued.
#![cfg(unix)]

use cm_store::TeamSettingsRecord;
use serde_json::json;

use crate::team::delegate::Caller;
use crate::team::tests::fixture;

#[tokio::test]
async fn tasks_are_named_by_number_in_every_tool() {
    let mut fixture = fixture().await;
    let (job, _claude) = fixture.started(json!({"priority": "high"})).await;
    let (listed, is_error) = fixture.call("list_tasks", json!({})).await;
    assert!(!is_error, "{listed}");
    assert_eq!(
        listed,
        json!({"tasks": [{"id": "T-0001", "title": "Fix login", "state": "working", "priority": "high", "helper": "Lucky"}]})
    );
    for name in ["T-0001", "t-1", "1", job.as_str()] {
        let (task, is_error) = fixture.call("get_task", json!({"job": name})).await;
        assert!(!is_error, "{name}: {task}");
        assert_eq!(task["id"], "T-0001");
        assert_eq!(task["job"], job.as_str());
        assert_eq!(task["task"], "Fix the login test");
    }
    let (missing, is_error) = fixture.call("get_task", json!({"job": "T-0002"})).await;
    assert!(is_error);
    assert_eq!(missing["error"], "there is no task T-0002 for this account");
    let (sent, is_error) = fixture
        .call(
            "message_task",
            json!({"job": "T-0001", "text": "Also the docs"}),
        )
        .await;
    assert!(!is_error, "{sent}");
    assert_eq!(sent["job"], job.as_str());
    let (paused, is_error) = fixture.call("pause", json!({"job": "T-0001"})).await;
    assert!(!is_error, "{paused}");
    assert_eq!(paused["id"], "T-0001");
    assert_eq!(paused["state"], "pausing");

    // Another main account does not see it, by either name.
    let other = fixture.other;
    let helper = fixture.helper;
    fixture
        .store
        .call(move |store| {
            store.set_team_settings(&TeamSettingsRecord {
                instance: other,
                enabled: true,
                helpers: vec![helper],
                agents: Vec::new(),
                factory_running: true,
            })
        })
        .await
        .unwrap();
    let stranger = Caller::new(other, fixture.repo.join("src"), None);
    for name in ["T-0001", job.as_str()] {
        let (answer, is_error) = fixture
            .call_as(&stranger, "get_task", json!({"job": name}))
            .await;
        assert!(is_error, "{answer}");
        assert!(
            answer["error"]
                .as_str()
                .unwrap()
                .starts_with("there is no task")
        );
    }
    let (listed, _) = fixture.call_as(&stranger, "list_tasks", json!({})).await;
    assert_eq!(listed, json!({"tasks": []}));
}

#[tokio::test]
async fn delegate_hands_the_helper_its_criteria_and_get_task_shows_them() {
    let mut fixture = fixture().await;
    let (answer, is_error) = fixture
        .call(
            "delegate",
            json!({"account": "Lucky", "task": "Fix the login test", "title": "Fix login",
                "criteria": "cargo test -p login passes"}),
        )
        .await;
    assert!(!is_error, "{answer}");
    let mut claude = fixture.claudes.recv().await.unwrap();
    let input = claude.read_input().await;
    assert!(
        input.starts_with("Fix the login test\n\n## Acceptance criteria"),
        "{input}"
    );
    assert!(input.ends_with("\ncargo test -p login passes"), "{input}");
    let instructions = claude.option("--append-system-prompt").unwrap();
    assert!(instructions.contains("[Changes requested"));
    let (task, _) = fixture.call("get_task", json!({"job": "T-0001"})).await;
    assert_eq!(task["criteria"], "cargo test -p login passes");
    assert_eq!(task["priority"], "normal");
}

#[tokio::test]
async fn the_factory_shows_its_switch_and_where_tasks_stand() {
    let mut fixture = fixture().await;
    let (factory, is_error) = fixture.call("factory", json!({})).await;
    assert!(!is_error, "{factory}");
    assert_eq!(factory, json!({"factory": "running", "counts": {}}));
    let (_job, _claude) = fixture.started(json!({})).await;
    let (factory, _) = fixture.call("factory", json!({})).await;
    assert_eq!(
        factory,
        json!({"factory": "running", "counts": {"working": 1}})
    );
    let (refused, is_error) = fixture.call("factory", json!({"running": false})).await;
    assert!(is_error, "only the user switches it: {refused}");
}

#[tokio::test]
async fn create_tasks_refuses_names_it_cannot_find_before_queueing_anything() {
    let fixture = fixture().await;
    let cases = [
        (
            json!({"tasks": [{"title": "a", "task": "x", "eligibility": {"accounts": ["Nobody"]}}]}),
            "Nobody is not one of the accounts",
        ),
        (
            json!({"tasks": [{"title": "a", "task": "x", "eligibility": {"agents": ["Codex"]}}]}),
            "Codex is not one of the agents",
        ),
        (
            json!({"tasks": [{"title": "a", "task": "x", "depends_on": ["T-0042"]}]}),
            "there is no task T-0042",
        ),
        (
            json!({"tasks": [{"title": "a", "task": "x"}], "folder": "repo"}),
            "not an absolute folder path",
        ),
        (
            json!({"tasks": [{"title": "a", "task": "x"}], "folder": fixture.root.join("elsewhere").to_str().unwrap()}),
            "is not in a folder shared with this account",
        ),
    ];
    for (arguments, expected) in cases {
        let (answer, is_error) = fixture.call("create_tasks", arguments).await;
        assert!(is_error, "{answer}");
        let error = answer["error"].as_str().unwrap();
        assert!(error.contains(expected), "{error}");
    }
    assert!(fixture.team.jobs().is_empty());
}

#[tokio::test]
async fn reviews_refuse_tasks_of_other_accounts_and_empty_feedback() {
    let mut fixture = fixture().await;
    let (_job, _claude) = fixture.started(json!({})).await;
    let (answer, is_error) = fixture
        .call("send_back", json!({"job": "T-0001", "feedback": "  "}))
        .await;
    assert!(is_error);
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .starts_with("feedback is empty")
    );
    let (answer, is_error) = fixture.call("accept", json!({"job": "T-0009"})).await;
    assert!(is_error);
    assert_eq!(answer["error"], "there is no task T-0009 for this account");
    let (answer, is_error) = fixture.call("update_task", json!({"job": "T-0001"})).await;
    assert!(is_error);
    assert_eq!(answer["error"], "give at least one thing to change");
    let (answer, is_error) = fixture
        .call("move_task", json!({"job": "T-0001", "before": "T-0001"}))
        .await;
    assert!(is_error);
    assert_eq!(answer["error"], "a task cannot move before itself");
}
