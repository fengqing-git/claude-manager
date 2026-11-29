//! A phone and a computer pair, open a session through a relay that only moves bytes, talk both
//! ways, lose the connection in the middle of a long message and carry on in a new session.
#![allow(clippy::unwrap_used)]

mod support;

use std::time::{Duration, Instant};

use cm_remote::{
    Admission, Body, ComputerId, ErrorCode, Event, EventOrder, MAX_MESSAGE_LEN,
    MAX_PHONE_MESSAGE_LEN, Message, PairingOffer, PairingRefusalReason, PairingRequest, PhoneHello,
    Platform, ProtocolVersions, PushKind, PushNotification, Received, RemoteError, Request,
    Response, SessionRefusalReason, StaticKeypair, SubscriptionId, VersionRange, WireMessage,
    refuse_unsupported,
};
use support::{
    Computer, connect, exchange, pair, pattern, take_events, take_requests, take_responses,
};
use zeroize::Zeroizing;

const FIVE_MIB: usize = 5 * 1024 * 1024;
const FEED: SubscriptionId = SubscriptionId(1);

fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(60)
}

/// The computer answers every request it received with `answer`.
fn serve(computer: &mut Computer, answer: impl Fn(&Request) -> Result<Body, RemoteError>) {
    for request in take_requests(&mut computer.received) {
        assert!(matches!(
            computer.serving.admit(&request),
            Admission::Accepted
        ));
        let response = computer
            .serving
            .finish(request.id, answer(&request))
            .unwrap();
        computer.channel().send(&response).unwrap();
    }
}

/// Connects with the computer taking messages as long as a channel carries, not only as long as
/// a phone's requests may be.
fn connect_for_anything(phone: &mut support::Phone, computer: &mut Computer) {
    connect(phone, computer);
    computer.channel().set_message_limit(MAX_MESSAGE_LEN);
}

fn event(sequence: u64, body: &[u8]) -> Message {
    Message::Event(Event {
        subscription: FEED,
        sequence,
        body: Zeroizing::new(body.to_vec()),
    })
}

#[test]
fn requests_responses_and_events_go_both_ways_with_a_five_mebibyte_message() {
    let (mut phone, mut computer) = pair();
    connect_for_anything(&mut phone, &mut computer);

    let (load, message) = phone.requests.start(
        "conversation.load",
        Zeroizing::new(br#"{"id":"c1"}"#.to_vec()),
        deadline(),
        "load",
    );
    phone.channel().send(&message).unwrap();
    let (upload, message) =
        phone
            .requests
            .start("attachment.add", pattern(FIVE_MIB, 1), deadline(), "upload");
    phone.channel().send(&message).unwrap();
    exchange(&mut phone, &mut computer);

    serve(&mut computer, |request| match request.method.as_str() {
        "conversation.load" => Ok(pattern(FIVE_MIB, 2)),
        "attachment.add" if request.body == pattern(FIVE_MIB, 1) => Ok(Body::default()),
        _ => Err(RemoteError {
            code: ErrorCode::BadRequest,
            message: "unexpected".to_owned(),
        }),
    });
    // The computer's ping goes out ahead of the five mebibytes it queued first.
    computer.channel().ping(b"still there?").unwrap();
    exchange(&mut phone, &mut computer);

    let mut outcomes = take_responses(&mut phone.received)
        .into_iter()
        .map(|response| phone.requests.complete(response).unwrap())
        .collect::<Vec<_>>();
    outcomes.sort_by_key(|(context, _)| *context);
    assert_eq!(outcomes[0].0, "load");
    assert_eq!(outcomes[0].1.as_ref().unwrap(), &pattern(FIVE_MIB, 2));
    assert_eq!(outcomes[1].0, "upload");
    assert!(outcomes[1].1.as_ref().unwrap().is_empty());
    assert!(phone.requests.is_empty());
    assert_ne!(load, upload);
    assert!(
        matches!(&computer.received[..], [Received::Pong(payload)] if payload == b"still there?")
    );
    computer.received.clear();

    // The computer asks the phone something, and events flow in both directions.
    let mut asked = cm_remote::Requests::new();
    let (_, question) = asked.start("device.unlock", Body::default(), deadline(), ());
    computer.channel().send(&question).unwrap();
    phone.subscriptions.track(FEED, 0);
    for sequence in 0..3 {
        computer.channel().send(&event(sequence, b"delta")).unwrap();
    }
    phone
        .channel()
        .send(&Message::Event(Event {
            subscription: SubscriptionId(77),
            sequence: 0,
            body: pattern(FIVE_MIB, 3),
        }))
        .unwrap();
    exchange(&mut phone, &mut computer);

    for event in take_events(&mut phone.received) {
        assert_eq!(phone.subscriptions.observe(&event), EventOrder::Deliver);
    }
    assert_eq!(phone.subscriptions.next_sequence(FEED), Some(3));
    let [request] = &take_requests(&mut phone.received)[..] else {
        panic!("expected the computer's request");
    };
    let refusal = Message::Response(Response {
        id: request.id,
        result: Err(RemoteError {
            code: ErrorCode::Forbidden,
            message: "鎖定中".to_owned(),
        }),
    });
    phone.channel().send(&refusal).unwrap();
    exchange(&mut phone, &mut computer);

    let [from_phone] = &take_events(&mut computer.received)[..] else {
        panic!("expected the phone's event");
    };
    assert_eq!(from_phone.body, pattern(FIVE_MIB, 3));
    let [answer] = &take_responses(&mut computer.received)[..] else {
        panic!("expected the phone's answer");
    };
    let ((), result) = asked.complete(answer.clone()).unwrap();
    assert_eq!(result.unwrap_err().code, ErrorCode::Forbidden);
}

#[test]
fn a_connection_dropped_mid_message_recovers_in_a_new_session() {
    let (mut phone, mut computer) = pair();
    connect_for_anything(&mut phone, &mut computer);
    phone.subscriptions.track(FEED, 0);
    computer.channel().send(&event(0, b"zero")).unwrap();
    computer.channel().send(&event(1, b"one")).unwrap();
    exchange(&mut phone, &mut computer);
    for event in take_events(&mut phone.received) {
        assert_eq!(phone.subscriptions.observe(&event), EventOrder::Deliver);
    }

    let body = pattern(FIVE_MIB, 9);
    let (_, message) = phone
        .requests
        .start("attachment.add", body.clone(), deadline(), "upload");
    phone.channel().send(&message).unwrap();
    let frames = phone.transmit();
    let (delivered, stale) = frames.split_at(frames.len() / 2);
    delivered
        .iter()
        .for_each(|payload| computer.on_payload(payload));
    // This event is sealed but never arrives.
    computer.channel().send(&event(2, b"two")).unwrap();
    let lost = computer.transmit();
    assert_eq!(lost.len(), 1);

    // Both ends notice the drop and give up what was in flight.
    assert_eq!(
        phone.requests.abandon_all(),
        vec![(cm_remote::RequestId(1), "upload")]
    );
    phone.channel = None;
    computer.current = None;
    assert!(computer.serving.abandon_all().is_empty());

    connect_for_anything(&mut phone, &mut computer);
    // Frames of the old session that turn up late are set aside, not mistaken for the new one.
    let ignored = computer.ignored;
    stale
        .iter()
        .for_each(|payload| computer.on_payload(payload));
    assert_eq!(computer.ignored, ignored + stale.len());
    assert!(computer.channel().is_established());

    computer.channel().send(&event(3, b"three")).unwrap();
    exchange(&mut phone, &mut computer);
    let [live] = &take_events(&mut phone.received)[..] else {
        panic!("expected the live event");
    };
    assert_eq!(
        phone.subscriptions.observe(live),
        EventOrder::Gap { resend_from: 2 }
    );
    let (_, resend) = phone.requests.start(
        "feed.resend",
        Zeroizing::new(2u64.to_be_bytes().to_vec()),
        deadline(),
        "resend",
    );
    phone.channel().send(&resend).unwrap();
    let (_, retry) = phone
        .requests
        .start("attachment.add", body.clone(), deadline(), "retry");
    phone.channel().send(&retry).unwrap();
    exchange(&mut phone, &mut computer);

    for request in take_requests(&mut computer.received) {
        if request.method == "feed.resend" {
            computer.channel().send(&event(2, b"two")).unwrap();
            computer.channel().send(&event(3, b"three")).unwrap();
        } else {
            assert_eq!(request.body, body);
        }
        let response = Message::Response(Response {
            id: request.id,
            result: Ok(Body::default()),
        });
        computer.channel().send(&response).unwrap();
    }
    exchange(&mut phone, &mut computer);
    let resent: Vec<EventOrder> = take_events(&mut phone.received)
        .iter()
        .map(|event| phone.subscriptions.observe(event))
        .collect();
    assert_eq!(resent, vec![EventOrder::Deliver, EventOrder::Deliver]);
    assert_eq!(phone.subscriptions.next_sequence(FEED), Some(4));
    let completed: Vec<&str> = take_responses(&mut phone.received)
        .into_iter()
        .map(|response| phone.requests.complete(response).unwrap().0)
        .collect();
    assert_eq!(completed, vec!["resend", "retry"]);
}

#[test]
fn a_computer_ends_a_session_whose_phone_sends_more_than_a_request_holds() {
    let (mut phone, mut computer) = pair();
    connect(&mut phone, &mut computer);
    let (_, message) = phone.requests.start(
        "attachment.add",
        pattern(MAX_PHONE_MESSAGE_LEN, 4),
        deadline(),
        "upload",
    );
    phone.channel().send(&message).unwrap();
    let frames = phone.transmit();
    computer.on_payload(&frames[0]);
    assert!(computer.current.is_none(), "refused at the first frame");
    let ignored = computer.ignored;
    frames[1..]
        .iter()
        .for_each(|payload| computer.on_payload(payload));
    assert_eq!(computer.ignored, ignored + frames.len() - 1);
    assert!(computer.received.is_empty());
}

#[test]
fn a_replayed_session_request_cannot_displace_the_live_session() {
    let (mut phone, mut computer) = pair();
    let request = phone.connect();
    computer.on_payload(&request);
    exchange(&mut phone, &mut computer);
    let live = computer.channel().session_id();

    // The relay replays the phone's first message: the computer answers, but waits.
    computer.on_payload(&request);
    assert!(computer.pending.is_some());
    let answer = computer.transmit();
    assert_eq!(answer.len(), 1);
    assert_eq!(computer.channel().session_id(), live);

    // A frame the replayer makes up for the pending session only discards that session.
    let session = computer.pending.as_ref().unwrap().session_id();
    let forged = WireMessage::SessionFrame {
        session,
        frame: &[0u8; 64],
    }
    .encode();
    computer.on_payload(&forged);
    assert!(computer.pending.is_none());

    let (_, message) = phone
        .requests
        .start("status.get", Body::default(), deadline(), "status");
    phone.channel().send(&message).unwrap();
    exchange(&mut phone, &mut computer);
    serve(&mut computer, |_| Ok(Zeroizing::new(b"ok".to_vec())));
    exchange(&mut phone, &mut computer);
    let [response] = &take_responses(&mut phone.received)[..] else {
        panic!("the live session should still answer");
    };
    assert!(response.result.is_ok());
}

#[test]
fn an_unknown_phone_and_an_unknown_version_are_told_why() {
    let (mut phone, mut computer) = pair();
    computer.phone_key = None;
    let request = phone.connect();
    computer.on_payload(&request);
    exchange(&mut phone, &mut computer);
    assert_eq!(phone.refusals, vec![SessionRefusalReason::UnknownPhone]);
    assert!(computer.pending.is_none());

    let mut newer = phone.connect();
    newer[0] = 2;
    computer.on_payload(&newer);
    let [refusal] = &computer.transmit()[..] else {
        panic!("expected a refusal");
    };
    assert!(matches!(
        WireMessage::parse(refusal).unwrap(),
        WireMessage::SessionRefusal {
            reason: SessionRefusalReason::UnsupportedVersion,
            versions: VersionRange::OURS,
            ..
        }
    ));
}

#[test]
fn a_declined_pairing_reaches_the_phone_as_a_reason() {
    let computer = StaticKeypair::generate().unwrap();
    let offer = PairingOffer::new(computer.public()).unwrap();
    let hello = PhoneHello {
        device_name: "iPad".to_owned(),
        platform: Platform::Ios,
        app_version: "1.0.0".to_owned(),
        protocol_versions: ProtocolVersions::new(&[1]).unwrap(),
    };
    let phone = StaticKeypair::generate().unwrap();
    let (_, handshake) = PairingRequest::start(&phone, &offer, &hello).unwrap();
    let mut request = WireMessage::PairingRequest(&handshake).encode();

    let refusal = WireMessage::PairingRefusal {
        reason: PairingRefusalReason::Declined,
        versions: VersionRange::OURS,
    }
    .encode();
    assert!(matches!(
        WireMessage::parse(&refusal).unwrap(),
        WireMessage::PairingRefusal {
            reason: PairingRefusalReason::Declined,
            ..
        }
    ));

    request[0] = 3;
    let unsupported = refuse_unsupported(&request).unwrap();
    assert!(matches!(
        WireMessage::parse(&unsupported).unwrap(),
        WireMessage::PairingRefusal {
            reason: PairingRefusalReason::UnsupportedVersion,
            ..
        }
    ));
}

fn notification(title: &str) -> PushNotification {
    PushNotification {
        kind: PushKind::NeedsYou,
        computer: ComputerId::from_bytes([4; 16]),
        account: [5; 16],
        conversation: Some([6; 16]),
        title: title.to_owned(),
        body: "Claude 想執行 cargo test".to_owned(),
        collapse_id: "c6".to_owned(),
        created_at_millis: 1_795_000_000_000,
    }
}

#[test]
fn the_push_key_rotates_inside_a_session_without_losing_a_notification() {
    let (mut phone, mut computer) = pair();
    connect(&mut phone, &mut computer);
    let first = notification("一").seal(computer.push.current()).unwrap();
    assert_eq!(phone.push.open(&first).unwrap().title, "一");

    // The offer is lost with the connection, so the computer repeats it in the next session.
    let offer = computer.push.offer().unwrap();
    computer.channel().send(&offer).unwrap();
    computer.transmit();
    computer.current = None;
    phone.channel = None;
    let in_flight = notification("二").seal(computer.push.current()).unwrap();

    connect(&mut phone, &mut computer);
    let offer = computer.push.offer().unwrap();
    computer.channel().send(&offer).unwrap();
    exchange(&mut phone, &mut computer);
    let Some(Received::Message(Message::PushKey(offer))) = phone.received.pop() else {
        panic!("expected the push key offer");
    };
    let confirmation = phone.push.accept(offer);
    phone.channel().send(&confirmation).unwrap();
    exchange(&mut phone, &mut computer);
    let Some(Received::Message(Message::PushKeyAccepted(rotation))) = computer.received.pop()
    else {
        panic!("expected the confirmation");
    };
    assert!(computer.push.confirm(rotation));

    // A notification sealed under the old key still opens, until one under the new key has.
    assert_eq!(phone.push.open(&in_flight).unwrap().title, "二");
    let third = notification("三").seal(computer.push.current()).unwrap();
    assert_eq!(phone.push.open(&third).unwrap().title, "三");
    assert!(phone.push.previous().is_none());
    assert!(phone.push.open(&in_flight).is_err());
}
