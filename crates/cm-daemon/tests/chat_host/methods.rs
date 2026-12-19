//! `chatHost.*`: records with revisions, images, limits, and what removes a host.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_proto::method;
use cm_proto::{
    ChatHostImageTarget, ChatHostRole, ChatHostState, ChatHostTarget, ChatRecord, DeleteInstance,
    ErrorCode, Event, MAX_CHAT_HOST_IMAGES, MAX_CHAT_HOSTS, MAX_CHAT_RECORD_BYTES,
    PutChatHostImage, UpdateChatHost,
};
use serde_json::json;

use crate::common::next_event;
use crate::support::Held;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0";

fn update(host: &str, record: serde_json::Value, revision: u32) -> UpdateChatHost {
    UpdateChatHost {
        host: host.into(),
        record: ChatRecord(record),
        revision,
    }
}

#[tokio::test]
async fn records_change_only_from_the_revision_they_were_read_at() {
    let held = Held::start().await;
    let host = held.create().await;
    let updated = held
        .client
        .call::<method::ChatHostUpdate>(update(
            &host.id,
            json!({"v": 1, "draft": "hi"}),
            host.revision,
        ))
        .await
        .unwrap();
    assert_ne!(updated.revision, host.revision);
    assert_eq!(updated.record.0["draft"], "hi");

    let stale = held
        .client
        .call::<method::ChatHostUpdate>(update(
            &host.id,
            json!({"v": 1, "draft": "lost"}),
            host.revision,
        ))
        .await
        .unwrap_err();
    assert_eq!(stale.code, ErrorCode::Conflict);
    let kept = held.host(&host.id).await.unwrap();
    assert_eq!(
        (kept.revision, kept.record),
        (updated.revision, updated.record)
    );

    let too_big = json!({"draft": "x".repeat(MAX_CHAT_RECORD_BYTES)});
    let mut too_deep = json!({});
    for _ in 0..40 {
        too_deep = json!({ "a": too_deep });
    }
    for refused in [too_big, too_deep, json!(["not", "an", "object"])] {
        let error = held
            .client
            .call::<method::ChatHostUpdate>(update(&host.id, refused.clone(), kept.revision))
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        assert_eq!(
            held.create_with(refused).await.unwrap_err().code,
            ErrorCode::InvalidRequest
        );
    }
    held.stop().await;
}

#[tokio::test]
async fn images_are_kept_by_the_host_within_their_limits() {
    let held = Held::start().await;
    let host = held.create().await;
    let put = |data: String| PutChatHostImage {
        host: host.id.clone(),
        data,
    };
    let added = held
        .client
        .call::<method::ChatHostPutImage>(put(STANDARD.encode(PNG)))
        .await
        .unwrap();
    assert_eq!(added.media_type, "image/png");
    let target = ChatHostImageTarget {
        host: host.id.clone(),
        image: added.id.clone(),
    };
    let image = held
        .client
        .call::<method::ChatHostImageGet>(target.clone())
        .await
        .unwrap();
    assert_eq!(STANDARD.decode(image.data).unwrap(), PNG);

    let svg = STANDARD.encode(b"<svg xmlns='http://www.w3.org/2000/svg'/>");
    let refused = held
        .client
        .call::<method::ChatHostPutImage>(put(svg))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidRequest);

    for _ in 1..MAX_CHAT_HOST_IMAGES {
        held.client
            .call::<method::ChatHostPutImage>(put(STANDARD.encode(PNG)))
            .await
            .unwrap();
    }
    let full = held
        .client
        .call::<method::ChatHostPutImage>(put(STANDARD.encode(PNG)))
        .await
        .unwrap_err();
    assert_eq!(full.code, ErrorCode::InvalidRequest);

    held.client
        .call::<method::ChatHostDropImage>(target.clone())
        .await
        .unwrap();
    let gone = held
        .client
        .call::<method::ChatHostImageGet>(target)
        .await
        .unwrap_err();
    assert_eq!(gone.code, ErrorCode::NotFound);
    let folder = held
        .daemon
        .paths
        .data_dir()
        .join("chats")
        .join(&host.id)
        .join("images");
    assert_eq!(
        std::fs::read_dir(folder).unwrap().count(),
        MAX_CHAT_HOST_IMAGES - 1
    );
    held.stop().await;
}

#[tokio::test]
async fn ending_a_host_or_deleting_its_account_removes_it() {
    let held = Held::start().await;
    let mut events = held.client.subscribe(None).await.unwrap();
    let ended = held.create().await;
    let program = held.program(&["sh", "-c", "exec sleep 60"], Some((80, 24)));
    drop(
        held.start_role(&ended.id, ChatHostRole::Terminal, program)
            .await,
    );
    held.client
        .call::<method::ChatHostEnd>(ChatHostTarget {
            host: ended.id.clone(),
        })
        .await
        .unwrap();
    next_event(
        &mut events,
        |event| matches!(event, Event::ChatHostRemoved(removed) if removed.id == ended.id),
    )
    .await;
    let chats = held.daemon.paths.data_dir().join("chats");
    assert!(!chats.join(&ended.id).exists());
    assert!(held.host(&ended.id).await.is_none());
    let again = held
        .client
        .call::<method::ChatHostEnd>(ChatHostTarget {
            host: ended.id.clone(),
        })
        .await
        .unwrap_err();
    assert_eq!(again.code, ErrorCode::NotFound);
    crate::common::eventually(|| async { held.status().await.sessions == 0 }).await;
    let run = held.daemon.paths.run_dir().join("chats").join(&ended.id);
    crate::common::eventually(|| {
        let run = run.clone();
        async move { !run.exists() }
    })
    .await;

    let kept = held.create().await;
    held.client
        .call::<method::InstanceDelete>(DeleteInstance {
            id: held.instance,
            confirm: "claude1".into(),
            delete_proxy: false,
        })
        .await
        .unwrap();
    next_event(
        &mut events,
        |event| matches!(event, Event::ChatHostRemoved(removed) if removed.id == kept.id),
    )
    .await;
    assert!(held.hosts().await.is_empty());
    assert!(!chats.join(&kept.id).exists());
    held.stop().await;
}

#[tokio::test]
async fn hosts_are_counted_and_belong_to_their_account() {
    let held = Held::start().await;
    let mut hosts = Vec::new();
    for _ in 0..MAX_CHAT_HOSTS {
        hosts.push(held.create().await);
    }
    let refused = held.create_with(json!({"v": 1})).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ChatLimitReached);
    assert_eq!(
        refused.param("limit"),
        Some(MAX_CHAT_HOSTS.to_string().as_str())
    );
    assert_eq!(held.hosts().await.len(), MAX_CHAT_HOSTS);
    // Closing a tab ends its host, which makes room for a new one.
    let closed = hosts.pop().unwrap();
    held.client
        .call::<method::ChatHostEnd>(ChatHostTarget { host: closed.id })
        .await
        .unwrap();
    hosts.push(held.create().await);
    assert_eq!(held.hosts().await.len(), MAX_CHAT_HOSTS);
    // So does one whose programs ended, which stays for its tab to go on from.
    let ended = hosts.pop().unwrap();
    let program = held.program(&["sh", "-c", "read x"], Some((80, 24)));
    let session = held
        .start_role(&ended.id, ChatHostRole::Terminal, program)
        .await;
    session
        .control()
        .send_input(bytes::Bytes::from_static(b"\n"))
        .await
        .unwrap();
    held.until(&ended.id, |host| {
        matches!(host.state, ChatHostState::Ended { .. })
    })
    .await;
    hosts.push(held.create().await);
    let refused = held.create_with(json!({"v": 1})).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ChatLimitReached);
    let listed = held.hosts().await;
    assert_eq!(listed.len(), MAX_CHAT_HOSTS + 1);
    let kept = listed.iter().find(|host| host.id == ended.id).unwrap();
    assert_eq!(kept.record, ended.record);

    let other = crate::common::ready_instance(&held.client, "Home")
        .await
        .instance;
    crate::common::share(&held.client, held.project.path(), other.id).await;
    let mut params = held.program(&["sh", "-c", "exec sleep 60"], Some((80, 24)));
    params.instance = other.slot.command();
    let slot = cm_proto::ChatHostSlot {
        id: hosts[0].id.clone(),
        role: ChatHostRole::Terminal,
    };
    let refused = cm_client::start_held(&held.app(), params, slot)
        .await
        .err()
        .unwrap();
    assert_eq!(refused.code, ErrorCode::InvalidRequest, "{refused:?}");
    held.stop().await;
}

#[tokio::test]
async fn removing_all_data_removes_every_host() {
    let held = Held::start().await;
    let host = held.create().await;
    let program = held.program(&["sh", "-c", "exec sleep 60"], None);
    drop(
        held.start_role(&host.id, ChatHostRole::Bridge, program)
            .await,
    );
    held.client
        .call::<method::SystemReset>(cm_proto::ResetParams {
            confirm: cm_proto::RESET_CONFIRMATION.into(),
        })
        .await
        .unwrap();
    assert!(held.hosts().await.is_empty());
    assert!(!held.daemon.paths.data_dir().join("chats").exists());
    held.stop().await;
}
