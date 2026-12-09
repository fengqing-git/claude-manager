//! A project that hands work in to its own queue and asks before landing: 駕駛員's merge runs
//! nothing and waits for the person, whose inbox names the command that would run.

use std::path::Path;

use cm_proto::{CrewInboxItem, CrewInboxKind, CrewProjectTarget, CrewTaskState, method};
use serde_json::json;

use crate::support::{Whole, commit, report};

const COMMAND: &str =
    r#"printf '%s' "$CM_TASK_ID" > "$CM_PROJECT_DIR/handed"; echo '{"id":"mq-1"}'"#;

async fn hand_ins(whole: &Whole, project: &str) -> Vec<CrewInboxItem> {
    let target = CrewProjectTarget {
        project: project.into(),
    };
    let inbox = whole
        .cli
        .call::<method::CrewInboxGet>(target)
        .await
        .unwrap();
    let items = inbox.items.into_iter();
    items
        .filter(|item| item.kind == CrewInboxKind::HandIn)
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_leads_hand_in_waits_for_the_person_where_the_project_asks_first() {
    let whole = Whole::start().await;
    let project = whole.project().await;
    whole.add_members(&project.id).await;
    let settings = json!({
        "project": project.id,
        "askBeforeLanding": true,
        "handIn": {"command": COMMAND},
    });
    let settings = serde_json::from_value(settings).unwrap();
    whole
        .cli
        .call::<method::CrewUpdateProject>(settings)
        .await
        .unwrap();
    let mut lead = whole.goal(&project.id, "Fix the login page").await;
    let page = lead
        .start(json!([{"title": "The page", "spec": "Write the page.", "member": "前端"}]))
        .await
        .remove(0);
    let codex = whole.codex.run(&page, 1).await;
    let working = whole
        .until(&page, "in its worktree", |task| task.worktree.is_some())
        .await;
    commit(
        Path::new(&working.worktree.unwrap()),
        "page.txt",
        "a page\n",
    );
    let mut tools = whole.agent_tools(&codex.server()).await;
    report(&mut tools, "The page is in").await;
    codex.tell("say", "Done.");
    whole.until_state(&page, CrewTaskState::Done).await;

    let merged = lead.call("merge", json!({"tasks": [page]})).await;
    let result = &merged["results"][0];
    assert_eq!(result["result"], "refused", "{merged}");
    assert!(
        result["reason"]
            .as_str()
            .unwrap()
            .contains("asks before handing in"),
        "{merged}"
    );
    assert!(!whole.repo.join("handed").exists(), "nothing ran");
    let task = whole.task(&page).await;
    assert_eq!((task.state, task.hand_in), (CrewTaskState::Done, None));
    let asked = hand_ins(&whole, &project.id).await;
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0].task.as_deref(), Some(page.as_str()));
    assert_eq!(asked[0].detail.as_deref(), Some(COMMAND));

    // It waits as well after the daemon starts again.
    drop(lead);
    let whole = whole.restarted(|_| {}).await;
    assert_eq!(hand_ins(&whole, &project.id).await, asked);
    assert!(!whole.repo.join("handed").exists());
}
