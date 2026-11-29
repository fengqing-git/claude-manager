use proptest::prelude::*;
use zeroize::Zeroizing;

use super::*;
use crate::channel::{Channel, Message, Received, Request, RequestId};
use crate::keys::StaticKeypair;
use crate::pairing::{PairingOffer, PairingRequest, PhoneHello, Platform};
use crate::session;
use crate::version::ProtocolVersions;
use crate::wire::{SessionId, WireMessage};

const RELAY_LIMIT: usize = 65_536;
const ID: SessionId = SessionId::from_bytes([3; 8]);

fn most_versions() -> ProtocolVersions {
    let all: Vec<u16> = (1..=16).collect();
    ProtocolVersions::new(&all).unwrap()
}

/// A phone and a computer that agreed on a version, each sending under `limit`.
fn established(limit: PayloadLimit) -> (Channel, Channel) {
    let (phone_session, computer_session) = session::connected();
    let mut phone = Channel::phone(phone_session, ID, most_versions()).unwrap();
    let mut computer = Channel::computer(computer_session, ID, most_versions());
    phone.set_payload_limit(limit);
    computer.set_payload_limit(limit);
    deliver(&mut phone, &mut computer);
    deliver(&mut computer, &mut phone);
    assert!(phone.is_established() && computer.is_established());
    (phone, computer)
}

/// Hands everything `from` sends to `to`, checking each payload against `from`'s limit, and
/// returns the received messages with the longest payload seen.
fn deliver(from: &mut Channel, to: &mut Channel) -> (Vec<Message>, usize) {
    let mut messages = Vec::new();
    let mut longest = 0;
    while let Some(payload) = from.poll_transmit().unwrap() {
        assert!(payload.len() <= from.payload_limit().max_payload_len());
        longest = longest.max(payload.len());
        let WireMessage::SessionFrame { frame, .. } = WireMessage::parse(&payload).unwrap() else {
            panic!("expected a session frame");
        };
        if let Some(Received::Message(message)) = to.receive(frame).unwrap() {
            messages.push(message);
        }
    }
    (messages, longest)
}

fn request(id: u64, body_len: usize) -> Message {
    Message::Request(Request {
        id: RequestId(id),
        method: "attachment.add".to_owned(),
        body: Zeroizing::new((0..body_len).map(|index| (index % 253) as u8).collect()),
    })
}

fn body_len(message: &Message) -> usize {
    match message {
        Message::Request(request) => request.body.len(),
        other => panic!("expected a request, got {other:?}"),
    }
}

#[test]
fn the_default_is_the_relays_limit_and_leaves_room_for_every_header() {
    assert_eq!(PayloadLimit::default().max_payload_len(), RELAY_LIMIT);
    assert_eq!(FRAME_OVERHEAD, 26);
    assert_eq!(PayloadLimit::DEFAULT.frame_len(), RELAY_LIMIT - 26);
    assert_eq!(
        PayloadLimit::new(RELAY_LIMIT).unwrap(),
        PayloadLimit::DEFAULT
    );
}

#[test]
fn a_limit_too_small_for_a_pairing_request_is_refused() {
    assert_eq!(PayloadLimit::MIN, 1122);
    assert!(matches!(
        PayloadLimit::new(PayloadLimit::MIN - 1),
        Err(Error::PayloadLimit {
            minimum: 1122,
            actual: 1121
        })
    ));
    assert!(PayloadLimit::new(0).is_err());
    let smallest = PayloadLimit::new(PayloadLimit::MIN).unwrap();
    assert_eq!(smallest.max_payload_len(), PayloadLimit::MIN);
}

#[test]
fn a_larger_limit_is_capped_at_one_full_frame() {
    let limit = PayloadLimit::new(1 << 20).unwrap();
    assert_eq!(limit.max_payload_len(), MAX_PAYLOAD_LEN);
    assert_eq!(limit.frame_len(), 65_535 - TAG_LEN);
}

#[test]
fn nothing_this_crate_sends_under_the_default_exceeds_the_relays_limit() {
    let (mut phone, mut computer) = established(PayloadLimit::DEFAULT);
    let overhead = request(1, 0).encode().unwrap().len();
    // Exactly one frame's worth, one byte more, and a long message.
    let lens = [
        PayloadLimit::DEFAULT.frame_len() - 1 - overhead,
        PayloadLimit::DEFAULT.frame_len() - overhead,
        200_000,
    ];
    for (id, len) in lens.iter().enumerate() {
        phone.send(&request(id as u64, *len)).unwrap();
    }
    phone.ping(&[0xff; crate::MAX_PING_LEN]).unwrap();
    let (received, longest) = deliver(&mut phone, &mut computer);
    assert_eq!(longest, RELAY_LIMIT);
    assert_eq!(received.iter().map(body_len).collect::<Vec<_>>(), lens);

    // The handshakes, at their longest, fit too.
    let computer_keys = StaticKeypair::generate().unwrap();
    let offer = PairingOffer::new(computer_keys.public()).unwrap();
    let hello = PhoneHello {
        device_name: "界".repeat(21) + "a",
        platform: Platform::Other(255),
        app_version: "9".repeat(32),
        protocol_versions: most_versions(),
    };
    let (_, handshake) =
        PairingRequest::start(&StaticKeypair::generate().unwrap(), &offer, &hello).unwrap();
    let payload = WireMessage::PairingRequest(&handshake).encode();
    assert!(payload.len() <= PayloadLimit::MIN);
    const { assert!(PayloadLimit::MIN <= RELAY_LIMIT) };
}

#[test]
fn the_smallest_limit_still_carries_the_version_agreement_and_long_messages() {
    let limit = PayloadLimit::new(PayloadLimit::MIN).unwrap();
    let (mut phone, mut computer) = established(limit);
    phone.send(&request(1, 20_000)).unwrap();
    phone.ping(b"ping").unwrap();
    let (received, longest) = deliver(&mut phone, &mut computer);
    assert_eq!(longest, PayloadLimit::MIN);
    assert_eq!(received.iter().map(body_len).collect::<Vec<_>>(), [20_000]);
}

#[test]
fn a_new_limit_applies_from_the_next_payload_even_mid_message() {
    let (mut phone, mut computer) = established(PayloadLimit::DEFAULT);
    phone.send(&request(1, 200_000)).unwrap();
    let first = phone.poll_transmit().unwrap().unwrap();
    assert_eq!(first.len(), RELAY_LIMIT);
    let WireMessage::SessionFrame { frame, .. } = WireMessage::parse(&first).unwrap() else {
        panic!("expected a session frame");
    };
    assert!(computer.receive(frame).unwrap().is_none());

    let smaller = PayloadLimit::new(4096).unwrap();
    phone.set_payload_limit(smaller);
    let (received, longest) = deliver(&mut phone, &mut computer);
    assert_eq!(longest, 4096);
    assert_eq!(received.iter().map(body_len).collect::<Vec<_>>(), [200_000]);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn every_payload_fits_the_configured_limit_and_messages_survive(
        max_payload_len in PayloadLimit::MIN..70_000,
        lens in proptest::collection::vec(0usize..150_000, 1..4),
    ) {
        let limit = PayloadLimit::new(max_payload_len).unwrap();
        let (mut phone, mut computer) = established(limit);
        for (id, len) in lens.iter().enumerate() {
            phone.send(&request(id as u64, *len)).unwrap();
            computer.send(&request(id as u64, *len)).unwrap();
        }
        let (at_computer, longest) = deliver(&mut phone, &mut computer);
        prop_assert!(longest <= limit.max_payload_len());
        prop_assert!(longest <= max_payload_len);
        prop_assert_eq!(at_computer.iter().map(body_len).collect::<Vec<_>>(), lens.clone());
        let (at_phone, _) = deliver(&mut computer, &mut phone);
        prop_assert_eq!(at_phone.iter().map(body_len).collect::<Vec<_>>(), lens);
    }
}
