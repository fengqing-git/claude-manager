//! This computer short of the files it may have open: agents on it start nothing new, accounts
//! go on, and what waited starts by itself once fewer are open.

use std::time::Duration;

use cm_proto::{CrewShortage, CrewTask, CrewTaskState, CrewWaitReason, method};
use serde_json::json;

use crate::support::Whole;

const LIMIT: u64 = 122_880;

/// Has the daemon read `percent` of the limit as open.
async fn fill(whole: &Whole, percent: u64) {
    let open = (LIMIT * percent).div_ceil(100);
    let programs = [("codex", 812, 2400)];
    assert!(cm_daemon::testing::set_open_files(whole.data(), open, LIMIT, &programs).await);
}

fn waits_for_files(task: &CrewTask) -> bool {
    task.state == CrewTaskState::Waiting
        && task.wait.as_ref().is_some_and(|wait| {
            wait.reason == CrewWaitReason::Memory && wait.short == Some(CrewShortage::Files)
        })
}

#[tokio::test(flavor = "multi_thread")]
async fn agents_wait_while_this_computer_is_short_of_files_and_go_on_by_themselves() {
    let whole = Whole::start().await;
    let project = whole.project().await;
    whole.add_members(&project.id).await;
    let mut lead = whole.goal(&project.id, "Fix the login page").await;
    let before = lead
        .start(json!([{"title": "The page", "spec": "Write the page.", "member": "前端"}]))
        .await
        .remove(0);
    let running = whole.codex.run(&before, 1).await;

    fill(&whole, 87).await;
    let mut ids = lead
        .start(json!([
            {"title": "The style", "spec": "Write the style.", "member": "前端"},
            {"title": "The server", "spec": "Write the server.", "member": "後端"},
        ]))
        .await;
    let (server, style) = (ids.pop().unwrap(), ids.pop().unwrap());
    whole
        .until(&style, "waiting for files", waits_for_files)
        .await;
    whole.member(&server, "Write the server.").await;
    assert_eq!(
        whole.task(&before).await.state,
        CrewTaskState::Working,
        "what runs goes on"
    );
    let listed = lead.call("tasks", json!({})).await.to_string();
    assert!(
        listed.contains("the files this computer may have open"),
        "{listed}"
    );

    // What has to start again waits as well.
    running.tell("limit", "");
    let is_resting = |task: &CrewTask| {
        task.wait
            .as_ref()
            .is_some_and(|wait| wait.reason == CrewWaitReason::Resting)
    };
    whole.until(&before, "resting", is_resting).await;
    let rest = serde_json::from_value(json!({"agent": whole.agent})).unwrap();
    whole.cli.call::<method::CrewEndRest>(rest).await.unwrap();
    for task in [&before, &style] {
        whole
            .until(task, "waiting for files", waits_for_files)
            .await;
    }

    // Between 80 % and 85 % they stay held.
    fill(&whole, 82).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(waits_for_files(&whole.task(&style).await));
    assert_eq!(
        whole.codex.runs().len(),
        1,
        "nothing else started on this computer"
    );

    fill(&whole, 79).await;
    whole.codex.run(&style, 1).await;
    let again = whole.codex.run(&before, 2).await;
    assert_eq!(
        (again.how(), again.thread()),
        ("thread/resume", running.thread())
    );
    again.given("Continue where you left off.").await;
    whole.until_state(&style, CrewTaskState::Working).await;
    fill(&whole, 10).await;
    whole.stop().await;
}
