//! The number of tasks at once the user sets for an account (`Instance::task_limit`): its
//! sub-sessions and the tasks it hands out or works on count together.

use cm_model::InstanceId;
use cm_proto::{Signal, TeamJobState};
use serde_json::json;

use super::{Fixture, fixture, result};

pub(super) async fn set_task_limit(fixture: &Fixture, account: InstanceId, limit: Option<u32>) {
    fixture
        .store
        .call(move |store| {
            let mut instance = store.instance(account)?.expect("the account exists");
            instance.task_limit = limit;
            store.update_instance(&instance)
        })
        .await
        .unwrap();
}

/// A delegation the limits hold back: it waits instead of being refused. Returns its id.
async fn queued_delegation(fixture: &Fixture) -> String {
    let (answer, is_error) = fixture
        .call(
            "delegate",
            json!({"account": "Lucky", "task": "Another one", "title": "Another"}),
        )
        .await;
    assert!(!is_error, "{answer}");
    assert_eq!(answer["state"], "queued", "{answer}");
    assert_eq!(answer["waiting"], "workers_busy", "{answer}");
    answer["job"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn the_main_accounts_number_holds_back_new_and_resumed_work_only() {
    let mut fixture = fixture().await;
    let (first, mut claude) = fixture.started(json!({})).await;
    // Lowered while a task runs: the task goes on, nothing new starts.
    set_task_limit(&fixture, fixture.main, Some(1)).await;
    let waiting = queued_delegation(&fixture).await;
    assert_eq!(
        fixture.team.job(&first).unwrap().state,
        TeamJobState::Working
    );

    fixture.team.pause(&first).await.unwrap();
    assert_eq!(claude.signal().await, Some(Signal::Int));
    claude.exit(130).await;
    fixture
        .until(&first, |job| job.state == TeamJobState::Paused)
        .await;
    // Its place goes to the task that waited.
    fixture.team.schedule().await;
    let mut second_claude = fixture.claudes.recv().await.unwrap();
    assert_eq!(second_claude.read_input().await, "Another one");
    fixture
        .until(&waiting, |job| {
            job.state == TeamJobState::Starting || job.state == TeamJobState::Working
        })
        .await;

    let (answer, is_error) = fixture.call("resume", json!({"job": first})).await;
    assert!(!is_error, "{answer}");
    assert_eq!(
        answer["state"], "queued",
        "it waits for room instead of being refused"
    );

    second_claude.say(result("done", false)).await;
    second_claude.exit(0).await;
    assert_eq!(fixture.waited(&waiting).await["state"], "review");
    // A sub-session Claude opened in the main account takes the one place.
    let sub_session = fixture.team.open_sub_session(fixture.main);
    fixture.team.schedule().await;
    assert_eq!(
        fixture.team.job(&first).unwrap().state,
        TeamJobState::Queued
    );
    drop(sub_session);
    fixture.team.schedule().await;
    let mut again = fixture.claudes.recv().await.unwrap();
    assert_eq!(
        again.read_input().await,
        "Continue the task you were working on."
    );
    assert_eq!(
        fixture.team.job(&first).unwrap().state,
        TeamJobState::Working
    );
}

#[tokio::test]
async fn the_helpers_number_counts_its_own_sub_sessions() {
    let mut fixture = fixture().await;
    set_task_limit(&fixture, fixture.helper, Some(1)).await;
    let sub_session = fixture.team.open_sub_session(fixture.helper);
    let waiting = queued_delegation(&fixture).await;
    drop(sub_session);
    fixture.team.schedule().await;
    let mut claude = fixture.claudes.recv().await.unwrap();
    assert_eq!(claude.read_input().await, "Another one");
    let _second = queued_delegation(&fixture).await;
    assert_eq!(
        fixture.team.job(&waiting).unwrap().state,
        TeamJobState::Working,
        "the one that waited runs"
    );

    // Raised: the waiting one starts with the next pass.
    set_task_limit(&fixture, fixture.helper, Some(3)).await;
    fixture.team.schedule().await;
    assert_eq!(
        fixture.claudes.recv().await.unwrap().read_input().await,
        "Another one"
    );
}

#[tokio::test]
async fn automatic_helpers_take_what_the_main_account_allows() {
    let mut fixture = fixture().await;
    let _main = fixture.team.open_sub_session(fixture.main);
    let _helper = fixture.team.open_sub_session(fixture.helper);
    // Lucky and Other on automatic count as 2 each: the main account runs 4 at once, all
    // of them on Lucky if it likes, and sub-sessions do not count.
    let mut running = Vec::new();
    for _ in 0..4 {
        running.push(fixture.started(json!({})).await);
    }
    queued_delegation(&fixture).await;
    assert_eq!(
        fixture.call("helpers", json!({})).await.0["helpers"][0]["concurrency"],
        "follows the main account's limit"
    );
}
