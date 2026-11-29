//! What a log could take from `Debug`: never what a message says, a name, an image or a key.
#![allow(clippy::unwrap_used)]

mod api_support;

use api_support::{chat, from_json, png, send, start};
use cm_chat_proto::{ChatEventBatch, ImageType};
use cm_remote::api::{
    ApiEvent, ApiRequest, ApiResponse, CallError, ComputerEvent, Delivery, ImagePart, Method,
    OutgoingImage, UploadedImage,
};
use cm_remote::{
    ComputerGrant, ComputerId, Event, Message, PhoneHello, Platform, PushKey, Request, RequestId,
    Response, SubscriptionId,
};
use serde_json::json;
use zeroize::Zeroizing;

const SAID: &str = "祕密的計畫";

#[track_caller]
fn leaves_out(printed: &str, said: &[&str]) {
    for said in said {
        assert!(!printed.contains(said), "{printed} shows {said}");
    }
}

fn body() -> Zeroizing<Vec<u8>> {
    Zeroizing::new(json!({ "text": SAID }).to_string().into_bytes())
}

#[test]
fn channel_messages_show_how_long_their_bodies_are_and_nothing_more() {
    let request = Request {
        id: RequestId(3),
        method: "chat.command".to_owned(),
        body: body(),
    };
    let printed = format!("{request:?}");
    assert!(printed.contains("chat.command") && printed.contains("bytes"));
    let response = Response {
        id: RequestId(3),
        result: Ok(body()),
    };
    let event = Message::Event(Event {
        subscription: SubscriptionId(1),
        sequence: 1,
        body: body(),
    });
    for printed in [printed, format!("{response:?}"), format!("{event:?}")] {
        // Neither the text nor its bytes as numbers.
        leaves_out(&printed, &[SAID, "123, 34"]);
    }
}

#[test]
fn requests_answers_and_events_name_only_their_kind() {
    let request = ApiRequest::Command(send(SAID, &[]).into());
    assert_eq!(format!("{request:?}"), "ApiRequest::Command(..)");
    let mut started = start(None, false);
    started.text = SAID.to_owned();
    leaves_out(
        &format!("{:?}", ApiRequest::StartChat(started.clone())),
        &[SAID],
    );
    leaves_out(&format!("{started:?}"), &[SAID]);
    let answer = ApiResponse::decode(
        Method::ItemText,
        json!({ "text": SAID }).to_string().as_bytes(),
    )
    .unwrap();
    assert_eq!(format!("{answer:?}"), "ApiResponse::ItemText(..)");
    let batch: ChatEventBatch = from_json(json!({
        "chat": chat(), "epoch": "e1", "next": 3,
        "events": [{ "seq": 2, "at": api_support::AT, "body": { "kind": "textAppended", "id": "a", "text": SAID } }],
    }));
    let renamed = ComputerEvent::Renamed {
        name: SAID.to_owned(),
    };
    for printed in [
        format!("{:?}", ApiEvent::Chat(batch.clone())),
        format!("{:?}", ApiEvent::Computer(renamed.clone())),
        format!("{:?}", Delivery::Chat(batch)),
        format!("{:?}", Delivery::Computer(renamed)),
    ] {
        leaves_out(&printed, &[SAID]);
    }
    let unreadable = serde_json::from_str::<u32>(&format!("\"{SAID}\"")).unwrap_err();
    leaves_out(&format!("{:?}", CallError::Unreadable(unreadable)), &[SAID]);
    let decoded = ApiRequest::decode(
        Method::Command,
        json!({ "chat": chat(), "key": "k", "action": { "kind": "send", "text": "hi", "when": SAID } })
            .to_string()
            .as_bytes(),
    )
    .unwrap_err();
    leaves_out(&format!("{decoded:?}"), &[SAID]);
}

#[test]
fn images_show_their_size() {
    let original = png(300);
    let image = OutgoingImage::new(chat().instance, ImageType::Png, original.clone()).unwrap();
    let uploaded = UploadedImage {
        account: chat().instance,
        media_type: ImageType::Png,
        bytes: original,
    };
    let part = ImagePart {
        upload: "u1".to_owned(),
        offset: 0,
        data: "iVBORw0KGgoAAAANSUhEUg==".to_owned(),
        sha256: "0".repeat(64),
    };
    for printed in [
        format!("{image:?}"),
        format!("{uploaded:?}"),
        format!("{part:?}"),
    ] {
        assert!(printed.contains("bytes"), "{printed}");
        leaves_out(&printed, &["137, 80", "iVBORw0K"]);
    }
}

#[test]
fn pairing_leaves_names_and_keys_out() {
    let hello = PhoneHello {
        device_name: "Zoe 的 Pixel".to_owned(),
        platform: Platform::Android,
        app_version: "1.0.0".to_owned(),
        protocol_versions: cm_remote::api::protocol_versions(),
    };
    let grant = ComputerGrant {
        computer_name: "書房 iMac".to_owned(),
        computer_id: ComputerId::from_bytes([1; 16]),
        protocol_version: 1,
        push_key: PushKey::from_bytes(&[0xab; 32]).unwrap(),
    };
    leaves_out(&format!("{hello:?}"), &["Zoe"]);
    leaves_out(&format!("{grant:?}"), &["171", "ab, "]);
}
