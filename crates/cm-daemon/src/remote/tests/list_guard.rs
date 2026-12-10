//! What a phone may not reach through an account's list, whatever it sends: a conversation the
//! list does not hold, a change after its switches were taken away, and a delete where the
//! computer cannot tell whether the conversation is open.

use std::time::Duration;

use cm_proto::ErrorCode;
use cm_remote::api::{ApiError, Missing, OpenPlace, PhoneCapability};
use serde_json::json;

use super::api::{connected, forbidden};
use super::list::{chat, fill};

const NOT_LISTED: Result<serde_json::Value, ApiError> = Err(ApiError::NotFound {
    what: Missing::Conversation,
});

/// A sub-agent's transcript, 協作's conversations once the computer told them apart, another
/// account's, or any id at all: none is in the list, so none is renamed, pinned or deleted.
#[tokio::test(start_paused = true)]
async fn only_a_conversation_the_list_holds_is_changed() {
    let mut api = connected().await;
    fill(&api);
    api.switches(true, true).await;
    let elsewhere = chat(99);
    for (method, body) in [
        ("list.rename", json!({"chat": elsewhere, "title": "x"})),
        ("list.rename", json!({"chat": elsewhere, "title": ""})),
        ("list.pin", json!({"chat": elsewhere, "pinned": true})),
        ("list.pin", json!({"chat": elsewhere, "pinned": false})),
        (
            "list.delete",
            json!({"chat": elsewhere, "confirm": true, "stop": true}),
        ),
    ] {
        assert_eq!(api.call(method, body.clone()).await, NOT_LISTED, "{body}");
    }
    assert!(api.lists.calls().is_empty(), "{:?}", api.lists.calls());

    // One that only ran in the background is in the list all the same.
    api.call("list.rename", json!({"chat": chat(5), "title": "Kept"}))
        .await
        .unwrap();
    assert_eq!(api.lists.calls().len(), 1);
}

/// The switches as they are when the change is made count, not as they were when the request
/// came: the list is read in between.
#[tokio::test(start_paused = true)]
async fn switches_taken_away_while_the_list_is_read_stop_the_change() {
    let mut api = connected().await;
    fill(&api);
    api.switches(true, true).await;
    for (method, body, taken) in [
        (
            "list.pin",
            json!({"chat": chat(4), "pinned": true}),
            PhoneCapability::Send,
        ),
        (
            "list.delete",
            json!({"chat": chat(4), "confirm": true}),
            PhoneCapability::FullAccess,
        ),
    ] {
        let pause = api.lists.pause_next_read();
        api.send(method, body).await;
        tokio::time::timeout(Duration::from_secs(5), pause.entered.notified())
            .await
            .unwrap_or_else(|_| panic!("{method} read the list first"));
        if taken == PhoneCapability::Send {
            api.harness
                .remote
                .set_phone(cm_proto::UpdatePairedPhone {
                    phone: api.id.to_string(),
                    name: None,
                    can_send: Some(false),
                    can_answer: None,
                    can_use_full_access: None,
                    can_start_stop: None,
                    can_use_terminal: None,
                })
                .await
                .unwrap();
            let (subscription, body) = api.next_event().await;
            assert_eq!(
                (subscription, &body["kind"]),
                (0, &json!("capabilitiesChanged"))
            );
        } else {
            api.switches(true, false).await;
        }
        pause.release.notify_one();
        assert_eq!(api.answer().await, forbidden(taken), "{method}");
        assert!(api.lists.calls().is_empty(), "{:?}", api.lists.calls());
        // Everything back on for the next.
        api.harness
            .remote
            .set_phone(cm_proto::UpdatePairedPhone {
                phone: api.id.to_string(),
                name: None,
                can_send: Some(true),
                can_answer: Some(true),
                can_use_full_access: Some(true),
                can_start_stop: None,
                can_use_terminal: None,
            })
            .await
            .unwrap();
        api.next_event().await;
    }
}

/// Another account could not say in time whether it has the conversation open: it counts as
/// open there, as the delete's own refusal says, not as the computer failing.
#[tokio::test(start_paused = true)]
async fn a_place_that_cannot_say_counts_as_open() {
    let mut api = connected().await;
    fill(&api);
    api.switches(true, true).await;
    let other = cm_chat_proto::InstanceId::from(uuid::Uuid::from_bytes([0xb2; 16]));
    api.lists.name("Home", other);
    let unsure = cm_proto::ApiError::new(ErrorCode::GuestUnreachable, "could not tell")
        .with_param("place", "account")
        .with_param("name", "Home");
    api.lists.refuse_deletes(Some(unsure));
    assert_eq!(
        api.call(
            "list.delete",
            json!({"chat": chat(4), "confirm": true, "stop": true})
        )
        .await,
        Err(ApiError::ChatOpen {
            place: OpenPlace::Unknown,
            account: Some(other),
        })
    );
    let linux = cm_proto::ApiError::new(ErrorCode::GuestUnreachable, "could not tell")
        .with_param("place", "linux");
    api.lists.refuse_deletes(Some(linux));
    assert_eq!(
        api.call("list.delete", json!({"chat": chat(4), "confirm": true}))
            .await,
        Err(ApiError::ChatOpen {
            place: OpenPlace::Unknown,
            account: None,
        })
    );
}
