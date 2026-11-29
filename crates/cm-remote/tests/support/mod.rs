//! A phone app and a daemon reduced to what they keep for each other, and a relay that only
//! moves payloads between them.

use cm_remote::{
    Body, Channel, ComputerGrant, ComputerId, DeviceId, Error, Event, Message, PairingInvite,
    PairingOffer, PairingRequest, PendingPairing, PhoneHello, Platform, ProtocolVersions,
    PublicKey, PushKey, PushKeyRing, PushKeys, Received, Request, Requests, Response, Serving,
    SessionId, SessionRefusalReason, SessionRequest, StaticKeypair, Subscriptions, VersionRange,
    WireMessage, accept_session, fit_text, refuse_unsupported,
};
use zeroize::Zeroizing;

/// What the relay's hello announces: no payload may be longer.
pub const RELAY_LIMIT: usize = 65_536;
pub const SERVER: &str = "https://relay.example";
const SIGN_IN_CODE: &str = "cmp_ERERERERERERERERERERERERERERERERERERERERERE";

pub fn versions() -> ProtocolVersions {
    ProtocolVersions::new(&[1, 2]).unwrap()
}

/// Bytes that differ from one message to the next, so a mix-up would show.
pub fn pattern(len: usize, seed: u8) -> Body {
    Zeroizing::new(
        (0..len)
            .map(|index| (index as u8).wrapping_mul(31).wrapping_add(seed))
            .collect(),
    )
}

fn take<T>(received: &mut Vec<Received>, pick: impl Fn(&Message) -> Option<T>) -> Vec<T> {
    let mut taken = Vec::new();
    received.retain(|item| {
        let picked = match item {
            Received::Message(message) => pick(message),
            _ => None,
        };
        let is_kept = picked.is_none();
        taken.extend(picked);
        is_kept
    });
    taken
}

pub fn take_requests(received: &mut Vec<Received>) -> Vec<Request> {
    take(received, |message| match message {
        Message::Request(request) => Some(request.clone()),
        _ => None,
    })
}

pub fn take_responses(received: &mut Vec<Received>) -> Vec<Response> {
    take(received, |message| match message {
        Message::Response(response) => Some(response.clone()),
        _ => None,
    })
}

pub fn take_events(received: &mut Vec<Received>) -> Vec<Event> {
    take(received, |message| match message {
        Message::Event(event) => Some(event.clone()),
        _ => None,
    })
}

pub struct Phone {
    pub keys: StaticKeypair,
    pub computer_key: PublicKey,
    pub push: PushKeyRing,
    pub requests: Requests<&'static str>,
    pub subscriptions: Subscriptions,
    pub channel: Option<Channel>,
    pub connecting: Option<(SessionId, SessionRequest)>,
    pub received: Vec<Received>,
    pub refusals: Vec<SessionRefusalReason>,
}

pub struct Computer {
    pub keys: StaticKeypair,
    pub phone_key: Option<PublicKey>,
    pub push: PushKeys,
    pub current: Option<Channel>,
    /// A session whose phone has not yet proven it is there.
    pub pending: Option<Channel>,
    pub serving: Serving,
    pub received: Vec<Received>,
    pub outgoing: Vec<Vec<u8>>,
    pub ignored: usize,
}

/// Pairs a new phone with a new computer the way the apps would: the computer shows an invite,
/// the phone scans it, both show the same confirmation code, and the rest goes as wire payloads.
pub fn pair() -> (Phone, Computer) {
    let computer_keys = StaticKeypair::generate().unwrap();
    let computer_device = DeviceId::parse("6f1c2b0e-8d4a-4c3e-9b7a-2e5f1d0c9a8b").unwrap();
    let offer = PairingOffer::new(computer_keys.public()).unwrap();
    let shown = PairingInvite::new(SERVER, SIGN_IN_CODE, computer_device, offer).unwrap();

    let scanned = PairingInvite::decode(&shown.encode(), &[SERVER]).unwrap();
    // The server names the computer whose code it redeemed; the phone checks it is this one.
    assert_eq!(*scanned.sign_in_code(), SIGN_IN_CODE);
    let paired_computer = computer_device.to_string();
    assert_eq!(
        DeviceId::parse(&paired_computer).unwrap(),
        scanned.computer_device()
    );
    let phone_keys = StaticKeypair::generate().unwrap();
    let hello = PhoneHello {
        device_name: "Zoe 的 Pixel".to_owned(),
        platform: Platform::Android,
        app_version: "1.0.0".to_owned(),
        protocol_versions: versions(),
    };
    let (request, handshake) = PairingRequest::start(&phone_keys, scanned.offer(), &hello).unwrap();
    let payload = WireMessage::PairingRequest(&handshake).encode();
    assert!(payload.len() <= RELAY_LIMIT);

    let WireMessage::PairingRequest(handshake) = WireMessage::parse(&payload).unwrap() else {
        panic!("expected a pairing request");
    };
    let (pending, received, reply) =
        PendingPairing::receive(&computer_keys, shown.offer(), handshake).unwrap();
    assert_eq!(received, hello);
    // The computer replies at once; both screens then show the same digits.
    let reply = WireMessage::PairingReply(&reply).encode();
    assert!(reply.len() <= RELAY_LIMIT);
    let WireMessage::PairingReply(handshake) = WireMessage::parse(&reply).unwrap() else {
        panic!("expected a pairing reply");
    };
    let awaiting = request.read_reply(handshake).unwrap();
    assert_eq!(pending.confirmation_code(), awaiting.confirmation_code());
    let push_key = PushKey::generate().unwrap();
    let grant = ComputerGrant {
        computer_name: fit_text("  Studio\n(Zoe’s Mac)", cm_remote::MAX_NAME_LEN),
        computer_id: ComputerId::generate().unwrap(),
        protocol_version: received
            .protocol_versions
            .highest_common(&versions())
            .unwrap(),
        push_key: push_key.clone(),
    };
    let phone_key = pending.phone_key();
    let sealed = WireMessage::PairingGrant(&pending.accept(&grant).unwrap()).encode();
    assert!(sealed.len() <= RELAY_LIMIT);

    let WireMessage::PairingGrant(sealed) = WireMessage::parse(&sealed).unwrap() else {
        panic!("expected a pairing grant");
    };
    let granted = awaiting.finish(sealed).unwrap();
    assert_eq!(granted.computer_id, grant.computer_id);
    assert_eq!(granted.computer_name, "Studio (Zoe’s Mac)");
    let phone = Phone {
        keys: phone_keys,
        computer_key: scanned.offer().computer_key(),
        push: PushKeyRing::new(granted.push_key),
        requests: Requests::new(),
        subscriptions: Subscriptions::new(),
        channel: None,
        connecting: None,
        received: Vec::new(),
        refusals: Vec::new(),
    };
    let computer = Computer {
        keys: computer_keys,
        phone_key: Some(phone_key),
        push: PushKeys::new(push_key),
        current: None,
        pending: None,
        serving: Serving::default(),
        received: Vec::new(),
        outgoing: Vec::new(),
        ignored: 0,
    };
    (phone, computer)
}

impl Phone {
    /// Starts a new session and returns the request to send.
    pub fn connect(&mut self) -> Vec<u8> {
        let (request, handshake) = SessionRequest::start(&self.keys, self.computer_key).unwrap();
        let session = SessionId::generate().unwrap();
        self.connecting = Some((session, request));
        self.channel = None;
        WireMessage::SessionRequest {
            session,
            handshake: &handshake,
        }
        .encode()
    }

    pub fn on_payload(&mut self, payload: &[u8]) {
        match WireMessage::parse(payload).unwrap() {
            WireMessage::SessionAnswer { session, handshake } => {
                let Some((expected, request)) = self.connecting.take() else {
                    return;
                };
                assert_eq!(session, expected);
                let session = request.finish(handshake).unwrap();
                self.channel = Some(Channel::phone(session, expected, versions()).unwrap());
            }
            WireMessage::SessionRefusal { reason, .. } => self.refusals.push(reason),
            WireMessage::SessionFrame { session, frame } => {
                let Some(channel) = self.channel.as_mut() else {
                    return;
                };
                if channel.session_id() != session {
                    return;
                }
                if let Some(received) = channel.receive(frame).unwrap() {
                    self.received.push(received);
                }
            }
            other => panic!("the phone did not expect {other:?}"),
        }
    }

    pub fn transmit(&mut self) -> Vec<Vec<u8>> {
        drain(self.channel.as_mut())
    }

    pub fn channel(&mut self) -> &mut Channel {
        self.channel.as_mut().unwrap()
    }
}

impl Computer {
    pub fn on_payload(&mut self, payload: &[u8]) {
        let message = match WireMessage::parse(payload) {
            Ok(message) => message,
            Err(_) => {
                self.outgoing.extend(refuse_unsupported(payload));
                return;
            }
        };
        match message {
            WireMessage::SessionRequest { session, handshake } => {
                let phone_key = self.phone_key;
                match accept_session(&self.keys, handshake, |key| Some(*key) == phone_key) {
                    Ok(accepted) => {
                        self.pending =
                            Some(Channel::computer(accepted.session, session, versions()));
                        let answer = WireMessage::SessionAnswer {
                            session,
                            handshake: &accepted.answer,
                        };
                        self.outgoing.push(answer.encode());
                    }
                    Err(Error::UnknownPhone) => {
                        let refusal = WireMessage::SessionRefusal {
                            session,
                            reason: SessionRefusalReason::UnknownPhone,
                            versions: VersionRange::OURS,
                        };
                        self.outgoing.push(refusal.encode());
                    }
                    Err(_) => self.ignored += 1,
                }
            }
            WireMessage::SessionFrame { session, frame } => self.on_frame(session, frame),
            _ => self.ignored += 1,
        }
    }

    fn on_frame(&mut self, session: SessionId, frame: &[u8]) {
        if let Some(pending) = self.pending.as_mut().filter(|c| c.session_id() == session) {
            match pending.receive(frame) {
                Ok(Some(Received::Established { .. })) => self.current = self.pending.take(),
                Ok(_) => {}
                Err(_) => self.pending = None,
            }
        } else if let Some(current) = self.current.as_mut().filter(|c| c.session_id() == session) {
            match current.receive(frame) {
                Ok(Some(received)) => self.received.push(received),
                Ok(None) => {}
                Err(_) => self.current = None,
            }
        } else {
            self.ignored += 1;
        }
    }

    pub fn transmit(&mut self) -> Vec<Vec<u8>> {
        let mut payloads = std::mem::take(&mut self.outgoing);
        payloads.extend(drain(self.pending.as_mut()));
        payloads.extend(drain(self.current.as_mut()));
        payloads
    }

    pub fn channel(&mut self) -> &mut Channel {
        self.current.as_mut().unwrap()
    }
}

fn drain(channel: Option<&mut Channel>) -> Vec<Vec<u8>> {
    let mut payloads = Vec::new();
    if let Some(channel) = channel {
        while let Some(payload) = channel.poll_transmit().unwrap() {
            payloads.push(payload);
        }
    }
    payloads
}

/// Lets the relay carry everything both sides have to say until both are quiet.
pub fn exchange(phone: &mut Phone, computer: &mut Computer) {
    loop {
        let to_computer = phone.transmit();
        let to_phone = computer.transmit();
        if to_computer.is_empty() && to_phone.is_empty() {
            return;
        }
        for payload in to_computer.iter().chain(&to_phone) {
            assert!(
                payload.len() <= RELAY_LIMIT,
                "the relay would close the socket"
            );
        }
        to_computer
            .iter()
            .for_each(|payload| computer.on_payload(payload));
        to_phone
            .iter()
            .for_each(|payload| phone.on_payload(payload));
    }
}

/// Opens a session and finishes the version agreement.
pub fn connect(phone: &mut Phone, computer: &mut Computer) {
    let request = phone.connect();
    computer.on_payload(&request);
    exchange(phone, computer);
    assert!(phone.channel().is_established());
    assert!(computer.channel().is_established());
    assert!(matches!(
        phone.received.pop(),
        Some(Received::Established { version: 2 })
    ));
}
