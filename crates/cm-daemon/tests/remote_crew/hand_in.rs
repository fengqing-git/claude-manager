//! A project that hands its work in to a queue of its own: a phone's merge hands the task in,
//! as the computer's does, and the phone is told it went, not that it was refused.

use std::path::Path;

use cm_proto::{CrewHandInState, CrewTaskState, method};
use serde_json::json;

use crate::setup::Crewed;
use crate::support::{commit, report};

const COMMAND: &str =
    r#"printf '%s' "$CM_TASK_ID" > "$CM_PROJECT_DIR/handed"; echo '{"id":"mq-1"}'"#;

#[tokio::test(flavor = "multi_thread")]
async fn a_phones_merge_where_the_project_hands_in_says_it_was_handed_in() {
    let mut crewed = Crewed::with_full_access().await;
    let project = crewed.whole.project().await;
    crewed.whole.add_members(&project.id).await;
    let settings = json!({
        "project": project.id,
        "askBeforeLanding": false,
        "handIn": {"command": COMMAND},
    });
    let settings = serde_json::from_value(settings).unwrap();
    crewed
        .whole
        .cli
        .call::<method::CrewUpdateProject>(settings)
        .await
        .unwrap();
    let mut lead = crewed.whole.goal(&project.id, "Fix the login page").await;
    let page = lead
        .start(json!([{"title": "The page", "spec": "Write the page.", "member": "前端"}]))
        .await
        .remove(0);
    let codex = crewed.whole.codex.run(&page, 1).await;
    let working = crewed
        .whole
        .until(&page, "in its worktree", |task| task.worktree.is_some())
        .await;
    commit(
        Path::new(&working.worktree.unwrap()),
        "page.txt",
        "a page\n",
    );
    let mut tools = crewed.whole.agent_tools(&codex.server()).await;
    report(&mut tools, "The page is in").await;
    codex.tell("say", "Done.");
    crewed.whole.until_state(&page, CrewTaskState::Done).await;

    let merged = crewed
        .call("crew.mergeTasks", json!({"tasks": [page]}))
        .await;
    // The computer handed it in: its command ran, the queue took it.
    crewed
        .whole
        .until(&page, "handed in", |task| {
            task.hand_in
                .as_ref()
                .is_some_and(|hand_in| hand_in.state == CrewHandInState::Queued)
        })
        .await;
    let handed = std::fs::read_to_string(crewed.whole.repo.join("handed")).unwrap();
    assert_eq!(handed, page);
    let merge = &merged["merges"][0];
    // An older phone reads `merged`, with what became of it in the computer's words.
    assert_eq!(merge["result"], "merged", "{merged}");
    assert_eq!(merge["isHandedIn"], true, "{merged}");
    assert!(
        merge["reason"]
            .as_str()
            .is_some_and(|reason| reason.contains("merge queue")),
        "{merged}"
    );
}
