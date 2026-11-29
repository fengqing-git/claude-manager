//! `chat.runningTasks` and `chat.tasks`: the tasks a live conversation runs, for the app's
//! sidebar alone, told when they change and once more, empty, when they end.

use cm_proto::chat::desktop::DesktopTaskKind;
use cm_proto::{ChatRunningTasks, ErrorCode, Event, RunningTasksQuery, method};
use serde_json::json;

use crate::common::next_event;
use crate::support::{Chats, event, turn_start};

fn told(event: Event) -> ChatRunningTasks {
    let Event::ChatTasks(change) = event else {
        unreachable!()
    };
    *change
}

#[tokio::test]
async fn running_tasks_are_read_by_the_app_and_told_as_they_start_and_end() {
    let chats = Chats::start().await;
    let started = chats.start_chat().await;
    let query = RunningTasksQuery {
        instance: chats.chat_instance(),
    };
    let none = chats
        .app
        .call::<method::ChatRunningTasksGet>(query.clone())
        .await
        .unwrap();
    assert!(
        none.is_empty(),
        "a conversation that runs no task: {none:?}"
    );
    let refused = chats
        .cli
        .call::<method::ChatRunningTasksGet>(query.clone())
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidRequest, "only the app asks");

    let mut events = chats.app.subscribe(None).await.unwrap();
    started.script.lines([
        turn_start("t1"),
        event(json!({ "kind": "tool_start", "id": "c1", "tool": "Agent",
            "input": { "description": "Read the parser", "run_in_background": true },
            "agent": null })),
        event(json!({ "kind": "agent_start", "tool": "c1", "agent": "a1",
            "description": "Read the parser", "type": "Explore", "isBackground": true,
            "parent": null })),
        event(json!({ "kind": "tool_start", "id": "s1", "tool": "Read",
            "input": { "file_path": "/src/parse.rs" }, "agent": "a1" })),
    ]);
    let first = told(
        next_event(
            &mut events,
            |event| matches!(event, Event::ChatTasks(change) if !change.tasks.is_empty()),
        )
        .await,
    );
    assert_eq!(first.chat, started.chat);
    assert_eq!(first.tasks[0].id, "c1");
    assert_eq!(first.tasks[0].kind, DesktopTaskKind::Agent);
    assert_eq!(first.tasks[0].title, "Read the parser");

    let read = chats
        .app
        .call::<method::ChatRunningTasksGet>(query.clone())
        .await
        .unwrap();
    assert_eq!(read.len(), 1);
    assert_eq!(read[0].chat, started.chat);
    let step = loop {
        let read = chats
            .app
            .call::<method::ChatRunningTasksGet>(query.clone())
            .await
            .unwrap();
        if let Some(step) = read[0].tasks[0].latest_step.clone() {
            break step;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    };
    assert_eq!(step.tool, "Read");

    started.script.lines([event(
        json!({ "kind": "agent_end", "agent": "a1", "reason": "answer", "answer": "Done." }),
    )]);
    let ended = told(
        next_event(
            &mut events,
            |event| matches!(event, Event::ChatTasks(change) if change.tasks.is_empty()),
        )
        .await,
    );
    assert_eq!(ended.chat, started.chat);
    let after = chats
        .app
        .call::<method::ChatRunningTasksGet>(query)
        .await
        .unwrap();
    assert!(after.is_empty());
}
