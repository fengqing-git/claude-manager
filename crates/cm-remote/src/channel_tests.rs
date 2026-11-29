use proptest::prelude::*;
use zeroize::Zeroizing;

use super::*;
use crate::push::{PushKey, PushKeyOffer, RotationId};
use crate::session;

const ID: SessionId = SessionId::from_bytes([5; 8]);

fn versions(list: &[u16]) -> ProtocolVersions {
    ProtocolVersions::new(list).unwrap()
}

fn pair(phone: &[u16], computer: &[u16]) -> (Channel, Channel) {
    let (phone_session, computer_session) = session::connected();
    (
        Channel::phone(phone_session, ID, versions(phone)).unwrap(),
        Channel::computer(computer_session, ID, versions(computer)),
    )
}

fn frame_of(payload: &[u8]) -> Vec<u8> {
    match WireMessage::parse(payload).unwrap() {
        WireMessage::SessionFrame { session, frame } => {
            assert_eq!(session, ID);
            frame.to_vec()
        }
        other => panic!("expected a session frame, got {other:?}"),
    }
}

/// Moves everything `from` has to send into `to` and returns what `to` received.
fn pump(from: &mut Channel, to: &mut Channel) -> Vec<Received> {
    let mut received = Vec::new();
    while let Some(payload) = from.poll_transmit().unwrap() {
        assert!(payload.len() <= from.payload_limit().max_payload_len());
        if let Some(item) = to.receive(&frame_of(&payload)).unwrap() {
            received.push(item);
        }
    }
    received
}

fn established() -> (Channel, Channel) {
    let (mut phone, mut computer) = pair(&[1, 2], &[1, 2, 3]);
    assert!(matches!(
        pump(&mut phone, &mut computer)[..],
        [Received::Established { version: 2 }]
    ));
    assert!(matches!(
        pump(&mut computer, &mut phone)[..],
        [Received::Established { version: 2 }]
    ));
    (phone, computer)
}

fn request(id: u64, len: usize) -> Message {
    Message::Request(Request {
        id: RequestId(id),
        method: "conversation.load".to_owned(),
        body: Zeroizing::new(vec![7; len]),
    })
}

/// A frame sealed by hand, as a phone that ignored the protocol would send it.
fn raw_frame(session: &mut Session, message: &[u8]) -> Vec<u8> {
    session.seal(&[&[0u8][..], message].concat()).unwrap()
}

#[test]
fn both_ends_agree_on_the_highest_common_version() {
    let (phone, computer) = established();
    assert_eq!(phone.version(), Some(2));
    assert_eq!(computer.version(), Some(2));
}

#[test]
fn the_computer_accepts_nothing_before_the_phone_hello() {
    let (mut phone_session, computer_session) = session::connected();
    let mut computer = Channel::computer(computer_session, ID, versions(&[1]));
    let frame = raw_frame(&mut phone_session, &request(1, 4).encode().unwrap());
    assert!(matches!(
        computer.receive(&frame),
        Err(ChannelError::Protocol(_))
    ));
    assert!(computer.is_closed());
    assert!(!computer.is_established());
    assert!(matches!(
        computer.receive(&frame),
        Err(ChannelError::Closed)
    ));
}

#[test]
fn even_an_ignorable_message_cannot_come_before_the_hello() {
    let (mut phone_session, computer_session) = session::connected();
    let mut computer = Channel::computer(computer_session, ID, versions(&[1]));
    let frame = raw_frame(&mut phone_session, &[0x90, 0, 0]);
    assert!(computer.receive(&frame).is_err());
}

#[test]
fn a_long_message_cannot_start_before_the_hello() {
    let (mut phone_session, computer_session) = session::connected();
    let mut computer = Channel::computer(computer_session, ID, versions(&[1]));
    let total = u32::try_from(MAX_MESSAGE_LEN).unwrap().to_be_bytes();
    let start = [&[1u8][..], &total, &[0; 16]].concat();
    let frame = phone_session.seal(&start).unwrap();
    assert!(matches!(
        computer.receive(&frame),
        Err(ChannelError::Protocol(_))
    ));
}

#[test]
fn a_frame_that_does_not_open_closes_the_channel() {
    let (mut phone, mut computer) = pair(&[1], &[1]);
    let mut frame = frame_of(&phone.poll_transmit().unwrap().unwrap());
    frame[0] ^= 1;
    assert!(matches!(
        computer.receive(&frame),
        Err(ChannelError::Crypto(_))
    ));
    assert!(computer.is_closed());
}

#[test]
fn a_version_mismatch_is_told_to_the_phone_before_closing() {
    let (mut phone, mut computer) = pair(&[1], &[2, 3]);
    let received = pump(&mut phone, &mut computer);
    assert!(matches!(
        &received[..],
        [Received::VersionMismatch { theirs }] if theirs.as_slice() == [1]
    ));
    assert!(computer.send(&request(1, 1)).is_err());
    let payload = computer.poll_transmit().unwrap().unwrap();
    assert!(computer.poll_transmit().unwrap().is_none());
    assert!(computer.is_closed());
    assert!(matches!(
        phone.receive(&frame_of(&payload)),
        Err(ChannelError::NoCommonVersion { theirs }) if theirs.as_slice() == [2, 3]
    ));
}

#[test]
fn messages_queued_early_wait_for_the_agreement() {
    let (mut phone, mut computer) = pair(&[1], &[1]);
    phone.send(&request(1, 3)).unwrap();
    let hello = phone.poll_transmit().unwrap().unwrap();
    assert!(phone.poll_transmit().unwrap().is_none());
    assert!(computer.receive(&frame_of(&hello)).unwrap().is_some());
    pump(&mut computer, &mut phone);
    assert!(matches!(
        &pump(&mut phone, &mut computer)[..],
        [Received::Message(Message::Request(request))] if request.id == RequestId(1)
    ));
}

#[test]
fn a_ping_passes_a_long_message_and_is_echoed() {
    let (mut phone, mut computer) = established();
    phone.send(&request(1, 200_000)).unwrap();
    let first = phone.poll_transmit().unwrap().unwrap();
    assert!(computer.receive(&frame_of(&first)).unwrap().is_none());

    computer.ping(b"are you there").unwrap();
    let ping = computer.poll_transmit().unwrap().unwrap();
    assert!(phone.receive(&frame_of(&ping)).unwrap().is_none());
    phone.ping(b"me too").unwrap();

    let received = pump(&mut phone, &mut computer);
    assert!(matches!(&received[0], Received::Pong(payload) if payload == b"are you there"));
    assert!(
        matches!(&received[1], Received::Message(Message::Request(request)) if request.body.len() == 200_000)
    );
    assert!(matches!(
        &pump(&mut computer, &mut phone)[..],
        [Received::Pong(payload)] if payload == b"me too"
    ));
}

#[test]
fn pings_must_wait_for_the_agreement_and_stay_short() {
    let (mut phone, _computer) = pair(&[1], &[1]);
    assert!(matches!(
        phone.ping(b"early"),
        Err(ChannelError::Protocol(_))
    ));
    let (mut phone, _computer) = established();
    assert!(matches!(
        phone.ping(&[0; MAX_PING_LEN + 1]),
        Err(ChannelError::Format(_))
    ));
}

#[test]
fn a_flood_of_pings_gets_only_a_bounded_number_of_pongs() {
    let (mut phone, mut computer) = established();
    for _ in 0..20 {
        phone.ping(b"x").unwrap();
    }
    assert!(pump(&mut phone, &mut computer).is_empty());
    assert_eq!(pump(&mut computer, &mut phone).len(), MAX_QUEUED_CONTROL);
}

#[test]
fn push_keys_only_go_from_the_computer_to_the_phone() {
    let offer = || {
        Message::PushKey(PushKeyOffer {
            rotation: RotationId(1),
            key: PushKey::from_bytes(&[3; 32]).unwrap(),
        })
    };
    let (mut phone, mut computer) = established();
    assert!(matches!(
        phone.send(&offer()),
        Err(ChannelError::Protocol(_))
    ));
    assert!(matches!(
        computer.send(&Message::PushKeyAccepted(RotationId(1))),
        Err(ChannelError::Protocol(_))
    ));
    computer.send(&offer()).unwrap();
    assert!(matches!(
        &pump(&mut computer, &mut phone)[..],
        [Received::Message(Message::PushKey(_))]
    ));
}

#[test]
fn a_push_key_from_the_phone_closes_the_channel() {
    let (mut phone_session, computer_session) = session::connected();
    let mut computer = Channel::computer(computer_session, ID, versions(&[1]));
    let hello = Control::Hello(versions(&[1])).encode().unwrap();
    computer
        .receive(&raw_frame(&mut phone_session, &hello))
        .unwrap();
    let offer = Message::PushKey(PushKeyOffer {
        rotation: RotationId(1),
        key: PushKey::from_bytes(&[3; 32]).unwrap(),
    });
    let frame = raw_frame(&mut phone_session, &offer.encode().unwrap());
    assert!(matches!(
        computer.receive(&frame),
        Err(ChannelError::Protocol(_))
    ));
}

#[test]
fn after_the_agreement_unknown_kinds_are_skipped_or_fatal_as_marked() {
    let (mut phone_session, computer_session) = session::connected();
    let mut computer = Channel::computer(computer_session, ID, versions(&[1]));
    let hello = Control::Hello(versions(&[1])).encode().unwrap();
    computer
        .receive(&raw_frame(&mut phone_session, &hello))
        .unwrap();
    let skippable = raw_frame(&mut phone_session, &[0x90, 0, 0, 1, 2]);
    assert!(computer.receive(&skippable).unwrap().is_none());
    let again = Control::Hello(versions(&[1])).encode().unwrap();
    assert!(matches!(
        computer.receive(&raw_frame(&mut phone_session, &again)),
        Err(ChannelError::Protocol(_))
    ));

    let (mut phone_session, computer_session) = session::connected();
    let mut computer = Channel::computer(computer_session, ID, versions(&[1]));
    computer
        .receive(&raw_frame(&mut phone_session, &hello))
        .unwrap();
    let required = raw_frame(&mut phone_session, &[0x30, 0, 0]);
    assert!(matches!(
        computer.receive(&required),
        Err(ChannelError::Format(FormatError::UnknownTag(0x30)))
    ));
}

#[test]
fn a_message_too_long_to_send_is_refused_and_the_channel_stays_open() {
    let (mut phone, _computer) = established();
    assert!(matches!(
        phone.send(&request(1, MAX_MESSAGE_LEN)),
        Err(ChannelError::Format(FormatError::TooLong { .. }))
    ));
    assert!(phone.send(&request(2, 10)).is_ok());
    assert_eq!(phone.queued_bytes(), request(2, 10).encode().unwrap().len());
}

#[test]
fn the_computer_takes_nothing_longer_than_a_request_from_its_first_frame() {
    let body = crate::api::limits::MAX_BODY_BYTES;
    let (mut phone, mut computer) = established();
    phone.send(&request(1, body)).unwrap();
    let received = pump(&mut phone, &mut computer);
    assert!(
        matches!(&received[..], [Received::Message(Message::Request(request))] if request.body.len() == body)
    );

    let too_long = MAX_PHONE_MESSAGE_LEN + 1 - request(2, 0).encode().unwrap().len();
    phone.send(&request(2, too_long)).unwrap();
    let first = phone.poll_transmit().unwrap().unwrap();
    assert!(matches!(
        computer.receive(&frame_of(&first)),
        Err(ChannelError::Format(FormatError::TooLong { limit, .. })) if limit == MAX_PHONE_MESSAGE_LEN
    ));
    assert!(computer.is_closed());

    // The phone's end takes what the computer may send; either end may be set otherwise.
    let (mut phone, mut computer) = established();
    computer
        .send(&request(3, 2 * MAX_PHONE_MESSAGE_LEN))
        .unwrap();
    assert_eq!(pump(&mut computer, &mut phone).len(), 1);
    computer.set_message_limit(MAX_MESSAGE_LEN);
    phone.send(&request(4, 2 * MAX_PHONE_MESSAGE_LEN)).unwrap();
    assert_eq!(pump(&mut phone, &mut computer).len(), 1);
    phone.set_message_limit(1024);
    computer.send(&request(5, 2048)).unwrap();
    let first = computer.poll_transmit().unwrap().unwrap();
    assert!(phone.receive(&frame_of(&first)).is_err());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn arbitrary_plaintext_from_an_authenticated_phone_never_panics(
        frames in proptest::collection::vec(proptest::collection::vec(any::<u8>(), 0..300), 1..12),
    ) {
        let (mut phone_session, computer_session) = session::connected();
        let mut computer = Channel::computer(computer_session, ID, versions(&[1]));
        let hello = Control::Hello(versions(&[1])).encode().unwrap();
        computer.receive(&raw_frame(&mut phone_session, &hello)).unwrap();
        for plaintext in frames {
            let frame = phone_session.seal(&plaintext).unwrap();
            if computer.receive(&frame).is_err() {
                prop_assert!(computer.is_closed());
                break;
            }
        }
    }

    #[test]
    fn arbitrary_bytes_in_place_of_a_frame_are_refused(frame in proptest::collection::vec(any::<u8>(), 0..300)) {
        let (_, mut computer) = pair(&[1], &[1]);
        prop_assert!(computer.receive(&frame).is_err());
        prop_assert!(computer.is_closed());
    }
}
