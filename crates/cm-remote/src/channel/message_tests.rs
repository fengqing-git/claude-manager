use pretty_assertions::assert_eq;
use proptest::prelude::*;

use super::*;

fn body(bytes: &[u8]) -> Body {
    Zeroizing::new(bytes.to_vec())
}

fn decode_message(bytes: &[u8]) -> Message {
    match decode(bytes).unwrap() {
        Decoded::Message(message) => message,
        other => panic!("expected an application message, got {other:?}"),
    }
}

#[test]
fn requests_responses_and_events_round_trip() {
    let request = Request {
        id: RequestId(7),
        method: "conversation.list".to_owned(),
        body: body(br#"{"limit":20}"#),
    };
    let encoded = Message::Request(request.clone()).encode().unwrap();
    assert!(matches!(decode_message(&encoded), Message::Request(decoded) if decoded == request));

    for result in [
        Ok(body(b"[]")),
        Err(RemoteError {
            code: ErrorCode::NotFound,
            message: "沒有這個對話".to_owned(),
        }),
        Err(RemoteError {
            code: ErrorCode::Other(1001),
            message: String::new(),
        }),
    ] {
        let response = Response {
            id: RequestId(7),
            result,
        };
        let encoded = Message::Response(response.clone()).encode().unwrap();
        assert!(
            matches!(decode_message(&encoded), Message::Response(decoded) if decoded == response)
        );
    }

    let event = Event {
        subscription: SubscriptionId(3),
        sequence: u64::MAX,
        body: body(b"delta"),
    };
    let encoded = Message::Event(event.clone()).encode().unwrap();
    assert!(matches!(decode_message(&encoded), Message::Event(decoded) if decoded == event));
}

#[test]
fn lays_out_kind_header_length_fields_and_body() {
    let encoded = Message::Event(Event {
        subscription: SubscriptionId(1),
        sequence: 2,
        body: body(b"hi"),
    })
    .encode()
    .unwrap();
    let mut expected = vec![EVENT, 0, 22];
    expected.extend_from_slice(&[1, 0, 8, 0, 0, 0, 0, 0, 0, 0, 1]);
    expected.extend_from_slice(&[2, 0, 8, 0, 0, 0, 0, 0, 0, 0, 2]);
    expected.extend_from_slice(b"hi");
    assert_eq!(encoded.to_vec(), expected);
}

#[test]
fn small_messages_round_trip() {
    let encoded = Message::Cancel(RequestId(9)).encode().unwrap();
    assert!(matches!(
        decode_message(&encoded),
        Message::Cancel(RequestId(9))
    ));
    let encoded = Message::PushKeyAccepted(RotationId(5)).encode().unwrap();
    assert!(matches!(
        decode_message(&encoded),
        Message::PushKeyAccepted(RotationId(5))
    ));
    let offer = PushKeyOffer {
        rotation: RotationId(6),
        key: PushKey::from_bytes(&[4; 32]).unwrap(),
    };
    let encoded = Message::PushKey(offer).encode().unwrap();
    let Message::PushKey(decoded) = decode_message(&encoded) else {
        panic!("expected a push key");
    };
    assert_eq!(decoded.rotation, RotationId(6));
    assert_eq!(decoded.key.as_bytes(), &[4; 32]);
}

#[test]
fn control_messages_round_trip() {
    let versions = ProtocolVersions::new(&[1, 2]).unwrap();
    let encoded = Control::Hello(versions.clone()).encode().unwrap();
    assert!(matches!(
        decode(&encoded).unwrap(),
        Decoded::Control(Control::Hello(decoded)) if decoded == versions
    ));
    let encoded = Control::Agreement {
        supported: versions.clone(),
        chosen: None,
    }
    .encode()
    .unwrap();
    assert!(matches!(
        decode(&encoded).unwrap(),
        Decoded::Control(Control::Agreement { chosen: None, .. })
    ));
    let encoded = Control::Ping(vec![1, 2, 3]).encode().unwrap();
    assert!(matches!(
        decode(&encoded).unwrap(),
        Decoded::Control(Control::Ping(payload)) if payload == [1, 2, 3]
    ));
    assert!(Control::Pong(vec![0; MAX_PING_LEN + 1]).encode().is_err());
}

#[test]
fn no_control_message_is_longer_than_the_agreement_with_the_most_versions() {
    let all: Vec<u16> = (1..=16).collect();
    let most = ProtocolVersions::new(&all).unwrap();
    let agreement = Control::Agreement {
        supported: most.clone(),
        chosen: Some(16),
    };
    assert_eq!(agreement.encode().unwrap().len(), MAX_CONTROL_LEN);
    for control in [
        Control::Hello(most),
        Control::Ping(vec![0; MAX_PING_LEN]),
        Control::Pong(vec![0; MAX_PING_LEN]),
    ] {
        assert!(control.encode().unwrap().len() <= MAX_CONTROL_LEN);
    }
}

#[test]
fn unknown_kinds_are_skipped_only_when_marked_ignorable() {
    assert!(matches!(
        decode(&[0x90, 0, 0, 1, 2, 3]).unwrap(),
        Decoded::Skipped
    ));
    assert_eq!(
        decode(&[0x30, 0, 0]).err(),
        Some(FormatError::UnknownTag(0x30))
    );
}

#[test]
fn an_unknown_ignorable_field_is_skipped_and_others_refused() {
    let encoded = Message::Cancel(RequestId(1)).encode().unwrap();
    let mut extended = vec![CANCEL, 0, 11 + 4];
    extended.extend_from_slice(&encoded[PREFIX_LEN..]);
    extended.extend_from_slice(&[0x81, 0, 1, 9]);
    assert!(matches!(
        decode(&extended).unwrap(),
        Decoded::Message(Message::Cancel(RequestId(1)))
    ));
    let last = extended.len() - 4;
    extended[last] = 0x05;
    assert_eq!(decode(&extended).err(), Some(FormatError::UnknownField(5)));
}

#[test]
fn bodies_where_none_belong_are_refused() {
    let mut encoded = Message::Cancel(RequestId(1)).encode().unwrap().to_vec();
    encoded.push(0);
    assert_eq!(
        decode(&encoded).err(),
        Some(FormatError::TrailingBytes { count: 1 })
    );
}

#[test]
fn method_names_and_sizes_are_checked() {
    let request = |method: &str, len: usize| {
        Message::Request(Request {
            id: RequestId(1),
            method: method.to_owned(),
            body: body(&vec![0; len]),
        })
        .encode()
    };
    assert_eq!(
        request("two words", 0).err(),
        Some(FormatError::Text("the method"))
    );
    assert!(request(&"m".repeat(MAX_METHOD_LEN + 1), 0).is_err());
    let overhead = request("m", 0).unwrap().len();
    assert!(request("m", MAX_MESSAGE_LEN - overhead).is_ok());
    assert!(matches!(
        request("m", MAX_MESSAGE_LEN - overhead + 1),
        Err(FormatError::TooLong { .. })
    ));
}

#[test]
fn a_header_longer_than_its_limit_is_refused_unread() {
    let mut encoded = vec![REQUEST];
    encoded.extend_from_slice(&u16::try_from(MAX_HEADER_LEN + 1).unwrap().to_be_bytes());
    assert!(matches!(decode(&encoded), Err(FormatError::TooLong { .. })));
}

proptest! {
    #[test]
    fn decoding_arbitrary_bytes_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
        let _ = decode(&bytes);
    }

    #[test]
    fn decoding_arbitrary_headers_of_every_kind_never_panics(
        kind in any::<u8>(),
        header in proptest::collection::vec(any::<u8>(), 0..128),
        body in proptest::collection::vec(any::<u8>(), 0..16),
    ) {
        let mut bytes = vec![kind];
        bytes.extend_from_slice(&u16::try_from(header.len()).unwrap().to_be_bytes());
        bytes.extend_from_slice(&header);
        bytes.extend_from_slice(&body);
        let _ = decode(&bytes);
    }
}
