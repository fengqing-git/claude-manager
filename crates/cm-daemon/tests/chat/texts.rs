//! A message's whole text, which memory let go of because nobody watched a large conversation,
//! comes from Claude Code's record by the message's `ref`.

use cm_proto::chat::{ItemBody, ItemTextQuery};
use cm_proto::{InstancePatch, UpdateInstance, method};
use serde_json::json;

use crate::support::{Chats, eventually, next, snapshot, user, user_ref};

const SESSION: &str = "2e9f8b40-af3c-4e5d-9071-3c4d5e6f7082";
const REFERENCE: &str = "00000000-0000-4000-8000-000000000007";

#[tokio::test]
async fn a_whole_text_memory_let_go_comes_from_the_record() {
    let chats = Chats::start().await;
    chats
        .cli
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: chats.instance,
            patch: InstancePatch {
                sync_host_sessions: Some(true),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();
    let long: String = (0..100_000)
        .map(|at| char::from(b'a' + (at % 26) as u8))
        .collect();
    let folder = chats.folder();
    let project = chats.library().join(cm_conversations::project_key(&folder));
    std::fs::create_dir_all(&project).unwrap();
    let line = json!({
        "type": "user", "uuid": REFERENCE, "parentUuid": null, "cwd": folder,
        "timestamp": "2026-11-17T08:00:00.000Z",
        "message": {"role": "user", "content": long},
    });
    std::fs::write(
        project.join(format!("{SESSION}.jsonl")),
        format!("{line}\n"),
    )
    .unwrap();

    let started = chats
        .start_chat_with(json!({"resume": {"session": SESSION, "isFork": false}}))
        .await;
    started
        .script
        .lines([user(&long), user_ref(REFERENCE, &long)]);
    let mut watch = chats
        .watch(&started.chat, "main", cm_proto::ViewerPlace::Tab)
        .await;
    let shown = snapshot(&next(&mut watch).await).clone();
    let message = shown
        .items
        .iter()
        .find(|item| matches!(item.body, ItemBody::User { .. }))
        .unwrap();
    assert!(
        matches!(
            message.body,
            ItemBody::User {
                text_total: Some(_),
                ..
            }
        ),
        "memory holds only its start"
    );
    let query = ItemTextQuery {
        chat: started.chat.clone(),
        item: message.id.clone(),
        offset: 0,
    };
    let from_memory = chats
        .app
        .call::<method::ChatItemText>(query.clone())
        .await
        .unwrap();
    drop(watch);

    // Nobody watches a conversation past 24 MiB: it lets its whole texts go.
    started.script.set_bytes(25 * 1024 * 1024);
    eventually(|| async { started.script.sheds() > 0 }).await;
    let from_record = chats.app.call::<method::ChatItemText>(query).await.unwrap();
    assert_eq!(from_record, from_memory);
    assert!(long.starts_with(&from_record.text));
    chats.stop().await;
}
