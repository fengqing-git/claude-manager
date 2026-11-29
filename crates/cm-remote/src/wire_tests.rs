use pretty_assertions::assert_eq;
use proptest::prelude::*;

use super::*;

const SESSION: SessionId = SessionId([1, 2, 3, 4, 5, 6, 7, 8]);

fn round_trip(message: WireMessage<'_>) {
    let encoded = message.encode();
    assert_eq!(WireMessage::parse(&encoded).unwrap(), message);
}

#[test]
fn every_message_round_trips() {
    let request = [9u8; REQUEST_LEN];
    let answer = [8u8; ANSWER_LEN];
    let frame = [7u8; 40];
    round_trip(WireMessage::PairingRequest(&[1u8; REQUEST_OVERHEAD + 20]));
    round_trip(WireMessage::PairingReply(&[2u8; REPLY_LEN]));
    round_trip(WireMessage::PairingGrant(&[3u8; GRANT_OVERHEAD + 20]));
    round_trip(WireMessage::PairingRefusal {
        reason: PairingRefusalReason::Declined,
        versions: VersionRange::OURS,
    });
    round_trip(WireMessage::SessionRequest {
        session: SESSION,
        handshake: &request,
    });
    round_trip(WireMessage::SessionAnswer {
        session: SESSION,
        handshake: &answer,
    });
    round_trip(WireMessage::SessionRefusal {
        session: SESSION,
        reason: SessionRefusalReason::UnknownPhone,
        versions: VersionRange::OURS,
    });
    round_trip(WireMessage::SessionFrame {
        session: SESSION,
        frame: &frame,
    });
}

#[test]
fn lays_out_version_tag_session_and_body() {
    let encoded = WireMessage::SessionFrame {
        session: SESSION,
        frame: &[0xaa; 16],
    }
    .encode();
    assert_eq!(&encoded[..10], &[1, 7, 1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(encoded.len(), 26);

    let refusal = WireMessage::PairingRefusal {
        reason: PairingRefusalReason::Expired,
        versions: VersionRange::OURS,
    }
    .encode();
    assert_eq!(refusal, vec![1, 3, 2, 1, 1]);
}

#[test]
fn handshakes_must_have_their_exact_sizes() {
    let mut short = WireMessage::SessionRequest {
        session: SESSION,
        handshake: &[0u8; REQUEST_LEN],
    }
    .encode();
    short.pop();
    assert!(matches!(
        WireMessage::parse(&short),
        Err(FormatError::Length { .. })
    ));
    let long = WireMessage::SessionAnswer {
        session: SESSION,
        handshake: &[0u8; ANSWER_LEN + 1],
    }
    .encode();
    assert!(matches!(
        WireMessage::parse(&long),
        Err(FormatError::TooLong { .. })
    ));
    let oversized_hello =
        WireMessage::PairingRequest(&[0u8; REQUEST_OVERHEAD + MAX_PAIRING_PAYLOAD_LEN + 1])
            .encode();
    assert!(matches!(
        WireMessage::parse(&oversized_hello),
        Err(FormatError::TooLong { .. })
    ));
}

/// The reply carries nothing but the handshake, and the grant is one sealed payload.
#[test]
fn pairing_replies_and_grants_have_their_sizes() {
    for (length, is_valid) in [
        (REPLY_LEN - 1, false),
        (REPLY_LEN, true),
        (REPLY_LEN + 1, false),
    ] {
        let encoded = WireMessage::PairingReply(&vec![0u8; length]).encode();
        assert_eq!(WireMessage::parse(&encoded).is_ok(), is_valid, "{length}");
    }
    for (length, is_valid) in [
        (GRANT_OVERHEAD - 1, false),
        (GRANT_OVERHEAD, true),
        (GRANT_OVERHEAD + MAX_PAIRING_PAYLOAD_LEN, true),
        (GRANT_OVERHEAD + MAX_PAIRING_PAYLOAD_LEN + 1, false),
    ] {
        let encoded = WireMessage::PairingGrant(&vec![0u8; length]).encode();
        assert_eq!(WireMessage::parse(&encoded).is_ok(), is_valid, "{length}");
    }
    assert_eq!(WireMessage::PairingGrant(&[0u8; 16]).encode()[..2], [1, 9]);
}

#[test]
fn frames_must_fit_one_noise_message() {
    let largest = vec![0u8; FRAME_LIMIT];
    let encoded = WireMessage::SessionFrame {
        session: SESSION,
        frame: &largest,
    }
    .encode();
    assert_eq!(encoded.len(), MAX_PAYLOAD_LEN);
    assert!(WireMessage::parse(&encoded).is_ok());

    let mut too_long = encoded;
    too_long.push(0);
    assert!(matches!(
        WireMessage::parse(&too_long),
        Err(FormatError::TooLong { .. })
    ));
    let too_short = WireMessage::SessionFrame {
        session: SESSION,
        frame: &[0u8; TAG_LEN - 1],
    }
    .encode();
    assert!(WireMessage::parse(&too_short).is_err());
}

#[test]
fn unknown_tags_and_versions_are_reported() {
    assert_eq!(
        WireMessage::parse(&[1, 0x42, 0, 0]),
        Err(FormatError::UnknownTag(0x42))
    );
    let mut newer = WireMessage::SessionRequest {
        session: SESSION,
        handshake: &[0u8; REQUEST_LEN],
    }
    .encode();
    newer[0] = 2;
    assert_eq!(
        WireMessage::parse(&newer),
        Err(FormatError::UnsupportedVersion(2))
    );
    assert_eq!(
        WireMessage::parse(&[0, 4]),
        Err(FormatError::UnsupportedVersion(0))
    );
    assert!(matches!(
        WireMessage::parse(&[1]),
        Err(FormatError::Truncated { .. })
    ));
}

#[test]
fn a_request_in_an_unknown_version_gets_a_refusal_it_can_read() {
    let mut newer = WireMessage::SessionRequest {
        session: SESSION,
        handshake: &[0u8; REQUEST_LEN],
    }
    .encode();
    newer[0] = 9;
    let refusal = refuse_unsupported(&newer).unwrap();
    assert_eq!(
        WireMessage::parse(&refusal).unwrap(),
        WireMessage::SessionRefusal {
            session: SESSION,
            reason: SessionRefusalReason::UnsupportedVersion,
            versions: VersionRange::OURS,
        }
    );

    let pairing = refuse_unsupported(&[9, PAIRING_REQUEST, 1, 2, 3]).unwrap();
    assert!(matches!(
        WireMessage::parse(&pairing).unwrap(),
        WireMessage::PairingRefusal {
            reason: PairingRefusalReason::UnsupportedVersion,
            ..
        }
    ));

    assert_eq!(refuse_unsupported(&[WIRE_VERSION, SESSION_REQUEST]), None);
    assert_eq!(refuse_unsupported(&[9, SESSION_FRAME, 0, 0]), None);
    assert_eq!(refuse_unsupported(&[9, SESSION_REQUEST, 1, 2]), None);
}

#[test]
fn refusals_from_newer_versions_are_read_and_their_additions_skipped() {
    let refusal = [
        7,
        SESSION_REFUSAL,
        1,
        2,
        3,
        4,
        5,
        6,
        7,
        8,
        99,
        5,
        7,
        0xde,
        0xad,
    ];
    assert_eq!(
        WireMessage::parse(&refusal).unwrap(),
        WireMessage::SessionRefusal {
            session: SESSION,
            reason: SessionRefusalReason::Other(99),
            versions: VersionRange {
                oldest: 5,
                newest: 7
            },
        }
    );
    // The same additions from a peer of this version break its format.
    let mut ours = refusal;
    ours[0] = WIRE_VERSION;
    assert_eq!(
        WireMessage::parse(&ours),
        Err(FormatError::TrailingBytes { count: 2 })
    );
    assert!(WireMessage::parse(&[1, PAIRING_REFUSAL, 1, 3, 2]).is_err());
}

#[test]
fn session_ids_are_random_and_printed_in_hex() {
    assert_ne!(
        SessionId::generate().unwrap(),
        SessionId::generate().unwrap()
    );
    assert_eq!(format!("{SESSION:?}"), "SessionId(0102030405060708)");
}

proptest! {
    #[test]
    fn parsing_arbitrary_bytes_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..256)) {
        if let Ok(message) = WireMessage::parse(&bytes) {
            let encoded = message.encode();
            prop_assert!(WireMessage::parse(&encoded).is_ok());
        }
        let _ = refuse_unsupported(&bytes);
    }

    #[test]
    fn parsing_arbitrary_frames_never_panics(
        tag in 0u8..10,
        body in proptest::collection::vec(any::<u8>(), 0..2048),
    ) {
        let mut payload = vec![WIRE_VERSION, tag];
        payload.extend_from_slice(&body);
        let _ = WireMessage::parse(&payload);
    }
}
