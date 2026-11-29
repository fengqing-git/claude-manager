use super::*;

fn computer_and_offer() -> (StaticKeypair, PairingOffer) {
    let computer = StaticKeypair::generate().unwrap();
    let offer = PairingOffer::new(computer.public()).unwrap();
    (computer, offer)
}

fn hello() -> PhoneHello {
    PhoneHello {
        device_name: "Pixel 11".to_owned(),
        platform: Platform::Android,
        app_version: "1.0.0".to_owned(),
        protocol_versions: ProtocolVersions::new(&[1]).unwrap(),
    }
}

fn grant(protocol_version: u16) -> ComputerGrant {
    ComputerGrant {
        computer_name: "Studio".to_owned(),
        computer_id: ComputerId::from_bytes([1; 16]),
        protocol_version,
        push_key: crate::PushKey::from_bytes(&[5; 32]).unwrap(),
    }
}

/// A phone that asked and read the reply, and the computer holding its request.
fn replied() -> (AwaitingGrant, PendingPairing) {
    let (computer, offer) = computer_and_offer();
    let phone = StaticKeypair::generate().unwrap();
    let (request, message) = PairingRequest::start(&phone, &offer, &hello()).unwrap();
    let (pending, _, reply) = PendingPairing::receive(&computer, &offer, &message).unwrap();
    (request.read_reply(&reply).unwrap(), pending)
}

/// The responder's side of a handshake made by hand, to write replies the computer never would.
fn responder(computer: &StaticKeypair, offer: &PairingOffer) -> HandshakeState {
    builder()
        .unwrap()
        .psk(PSK_LOCATION, offer.secret())
        .unwrap()
        .local_private_key(computer.private_bytes())
        .unwrap()
        .build_responder()
        .unwrap()
}

#[test]
fn a_phone_that_scanned_the_code_pairs_and_reads_the_grant() {
    let (computer, offer) = computer_and_offer();
    let device = crate::DeviceId::from_bytes([2; 16]);
    let code = "cmp_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    let shown = PairingInvite::new("https://relay.example", code, device, offer).unwrap();
    let scanned = PairingInvite::decode(&shown.encode(), &["https://relay.example"]).unwrap();
    let phone = StaticKeypair::generate().unwrap();

    let (request, message) = PairingRequest::start(&phone, scanned.offer(), &hello()).unwrap();
    assert_eq!(
        message.len(),
        REQUEST_OVERHEAD + hello().encode().unwrap().len()
    );
    let (pending, received, reply) =
        PendingPairing::receive(&computer, shown.offer(), &message).unwrap();
    assert_eq!(received, hello());
    assert_eq!(pending.phone_key(), phone.public());
    assert_eq!(reply.len(), REPLY_LEN);

    let awaiting = request.read_reply(&reply).unwrap();
    assert_eq!(awaiting.confirmation_code(), pending.confirmation_code());

    let sealed = pending.accept(&grant(1)).unwrap();
    assert_eq!(
        sealed.len(),
        GRANT_OVERHEAD + grant(1).encode().unwrap().len()
    );
    let granted = awaiting.finish(&sealed).unwrap();
    assert_eq!(granted.computer_name, "Studio");
    assert_eq!(granted.push_key.as_bytes(), &[5; 32]);
}

#[test]
fn a_grant_of_a_version_the_phone_did_not_offer_is_refused() {
    let (awaiting, pending) = replied();
    let sealed = pending.accept(&grant(2)).unwrap();
    assert!(matches!(
        awaiting.finish(&sealed),
        Err(Error::UnofferedVersion(2))
    ));
}

#[test]
fn a_request_made_without_the_secret_is_refused() {
    let (computer, offer) = computer_and_offer();
    let phone = StaticKeypair::generate().unwrap();
    let guessed = PairingOffer::new(computer.public()).unwrap();

    let (_, message) = PairingRequest::start(&phone, &guessed, &hello()).unwrap();
    assert!(matches!(
        PendingPairing::receive(&computer, &offer, &message),
        Err(Error::Noise(snow::Error::Decrypt))
    ));
}

#[test]
fn a_reply_from_anyone_but_the_computer_is_refused() {
    let (_, offer) = computer_and_offer();
    let impostor = StaticKeypair::generate().unwrap();
    let phone = StaticKeypair::generate().unwrap();

    let (request, message) = PairingRequest::start(&phone, &offer, &hello()).unwrap();
    // The impostor holds the secret but not the computer's private key: it reads nothing, and
    // has no reply to give.
    assert!(PendingPairing::receive(&impostor, &offer, &message).is_err());
    assert!(request.read_reply(&[0u8; REPLY_LEN]).is_err());
}

/// The digits come from the computer's fresh ephemeral key as much as from the phone's message,
/// so whoever writes the request cannot pick them: the same request answered twice shows other
/// digits, and the phone only has digits once it read the reply.
#[test]
fn the_phone_cannot_choose_the_digits() {
    let (computer, offer) = computer_and_offer();
    let phone = StaticKeypair::generate().unwrap();
    let (request, message) = PairingRequest::start(&phone, &offer, &hello()).unwrap();
    let answered: Vec<(PendingPairing, Vec<u8>)> = (0..4)
        .map(|_| {
            let (pending, _, reply) = PendingPairing::receive(&computer, &offer, &message).unwrap();
            (pending, reply)
        })
        .collect();
    let codes: std::collections::HashSet<u32> = answered
        .iter()
        .map(|(pending, _)| pending.confirmation_code().value())
        .collect();
    assert!(codes.len() >= 3, "{codes:?}");
    let (pending, reply) = &answered[2];
    let awaiting = request.read_reply(reply).unwrap();
    assert_eq!(awaiting.confirmation_code(), pending.confirmation_code());
}

/// A request made under another wire version, another kind of exchange or the first pairing
/// version is refused.
#[test]
fn the_handshake_binds_the_wire_version_its_kind_and_the_pairing_version() {
    let (computer, offer) = computer_and_offer();
    let phone = StaticKeypair::generate().unwrap();
    let params: NoiseParams = PATTERN.parse().unwrap();
    for prologue in [
        &b"cm-remote pairing v2"[..],
        b"cm-remote pairing v2\x02\x01",
        b"cm-remote pairing v2\x01\x04",
        b"cm-remote pairing v1\x01\x01",
    ] {
        let mut handshake = Builder::new(params.clone())
            .prologue(prologue)
            .unwrap()
            .psk(PSK_LOCATION, offer.secret())
            .unwrap()
            .local_private_key(phone.private_bytes())
            .unwrap()
            .remote_public_key(computer.public().as_bytes())
            .unwrap()
            .build_initiator()
            .unwrap();
        let message = write(&mut handshake, &hello().encode().unwrap()).unwrap();
        assert!(
            PendingPairing::receive(&computer, &offer, &message).is_err(),
            "{prologue:?}"
        );
    }
}

#[test]
fn tampered_requests_replies_and_grants_are_refused() {
    let (computer, offer) = computer_and_offer();
    let phone = StaticKeypair::generate().unwrap();

    let (_, mut message) = PairingRequest::start(&phone, &offer, &hello()).unwrap();
    let last = message.len() - 1;
    message[last] ^= 1;
    assert!(PendingPairing::receive(&computer, &offer, &message).is_err());

    let (request, message) = PairingRequest::start(&phone, &offer, &hello()).unwrap();
    let (_, _, mut reply) = PendingPairing::receive(&computer, &offer, &message).unwrap();
    reply[REPLY_LEN - 1] ^= 1;
    assert!(request.read_reply(&reply).is_err());

    let (awaiting, pending) = replied();
    let mut sealed = pending.accept(&grant(1)).unwrap();
    sealed[0] ^= 1;
    assert!(awaiting.finish(&sealed).is_err());
}

#[test]
fn a_reply_that_carries_anything_is_refused() {
    let (computer, offer) = computer_and_offer();
    let phone = StaticKeypair::generate().unwrap();
    let (request, message) = PairingRequest::start(&phone, &offer, &hello()).unwrap();
    let mut handshake = responder(&computer, &offer);
    read(&mut handshake, &message).unwrap();
    let reply = write(&mut handshake, b"more").unwrap();
    assert!(matches!(
        request.read_reply(&reply),
        Err(Error::Format(FormatError::TrailingBytes { count: 4 }))
    ));
}

/// Only the phone whose request was answered opens the grant, not another phone that asked with
/// the same QR code.
#[test]
fn a_grant_opens_only_for_the_phone_it_answers() {
    let (computer, offer) = computer_and_offer();
    let phone = StaticKeypair::generate().unwrap();
    let other = StaticKeypair::generate().unwrap();
    let (request, message) = PairingRequest::start(&phone, &offer, &hello()).unwrap();
    let (theirs, their_message) = PairingRequest::start(&other, &offer, &hello()).unwrap();
    let (pending, _, _) = PendingPairing::receive(&computer, &offer, &message).unwrap();
    let (_, _, their_reply) = PendingPairing::receive(&computer, &offer, &their_message).unwrap();
    let theirs = theirs.read_reply(&their_reply).unwrap();
    // Nor does the phone itself read a reply made for another phone's request.
    assert!(request.read_reply(&their_reply).is_err());
    let sealed = pending.accept(&grant(1)).unwrap();
    assert!(theirs.finish(&sealed).is_err());
}

#[test]
fn a_request_from_another_holder_of_the_secret_shows_other_digits() {
    let (computer, offer) = computer_and_offer();
    let phone = StaticKeypair::generate().unwrap();
    let (request, message) = PairingRequest::start(&phone, &offer, &hello()).unwrap();
    let (_, _, reply) = PendingPairing::receive(&computer, &offer, &message).unwrap();
    let genuine = request.read_reply(&reply).unwrap().confirmation_code();
    // Someone who photographed the code asks under the same name; each try is a fresh guess.
    let differing = (0..3)
        .filter(|_| {
            let impostor = StaticKeypair::generate().unwrap();
            let (_, message) = PairingRequest::start(&impostor, &offer, &hello()).unwrap();
            let (pending, _, _) = PendingPairing::receive(&computer, &offer, &message).unwrap();
            pending.confirmation_code() != genuine
        })
        .count();
    assert!(differing >= 2);
}

#[test]
fn the_offer_never_prints_its_secret() {
    let offer = PairingOffer::from_parts(
        PublicKey::from_array([1; 32]),
        Zeroizing::new([0xab; SECRET_LEN]),
    );
    let printed = format!("{offer:?}");
    assert!(printed.starts_with("PairingOffer { computer_key: PublicKey("));
    assert!(!printed.contains("171") && !printed.contains("q6ur"));
}
