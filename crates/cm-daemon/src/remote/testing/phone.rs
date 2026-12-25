//! A phone made of `cm_remote`'s phone side: it scans the QR code, pairs, opens sessions and
//! calls methods, all as payloads the test carries through the [`super::relay::FakeRelay`].

use cm_remote::api::protocol_versions;
use cm_remote::{
    AwaitingGrant, Body, Channel, ComputerGrant, ConfirmationCode, DeviceId, Message,
    PairingInvite, PairingRefusalReason, PairingRequest, PhoneHello, Platform, ProtocolVersions,
    PublicKey, Received, Request, RequestId, SessionId, SessionRefusalReason, SessionRequest,
    StaticKeypair, WireMessage,
};

pub(crate) const NAME: &str = "Zoe 的 iPhone";

pub(crate) struct FakePhone {
    pub(crate) device: DeviceId,
    pub(crate) platform: Platform,
    pub(crate) keys: StaticKeypair,
    pub(crate) versions: ProtocolVersions,
    computer: Option<PublicKey>,
    pairing: Option<PairingRequest>,
    /// Read the computer's reply; waiting for the grant.
    awaiting: Option<AwaitingGrant>,
    request: Option<(SessionId, SessionRequest)>,
    pub(crate) channel: Option<Channel>,
    next_request: u64,
    /// The push key the pairing gave.
    pub(crate) push_key: Option<cm_remote::PushKey>,
}

/// A refusal the computer sent.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    Pairing(PairingRefusalReason),
    Session(SessionRefusalReason),
}

impl FakePhone {
    pub(crate) fn new(device: u8) -> Self {
        Self {
            device: DeviceId::from_bytes([device; 16]),
            platform: Platform::Ios,
            keys: StaticKeypair::generate().expect("a key"),
            versions: protocol_versions(),
            computer: None,
            pairing: None,
            awaiting: None,
            request: None,
            channel: None,
            next_request: 0,
            push_key: None,
        }
    }

    /// The request a phone sends after scanning `qr`, signed in at `server`.
    pub(crate) fn scan(&mut self, qr: &str, server: &str) -> Vec<u8> {
        let invite = PairingInvite::decode(qr, &[server]).expect("a valid invite");
        let hello = PhoneHello {
            device_name: NAME.to_owned(),
            platform: self.platform,
            app_version: "1.0.3".to_owned(),
            protocol_versions: self.versions.clone(),
        };
        let (request, message) =
            PairingRequest::start(&self.keys, invite.offer(), &hello).expect("a request");
        self.computer = Some(invite.offer().computer_key());
        self.pairing = Some(request);
        WireMessage::PairingRequest(&message).encode()
    }

    /// Gives the pairing request up, as a phone does when the person leaves its screen, whether
    /// or not the reply came.
    pub(crate) fn withdraw(&mut self) -> Vec<u8> {
        if let Some(awaiting) = self.awaiting.take() {
            return awaiting.withdraw();
        }
        self.pairing.take().expect("a request").withdraw()
    }

    /// Reads the computer's reply to the request; then there are digits to show.
    pub(crate) fn read_reply(&mut self, payload: &[u8]) {
        let Ok(WireMessage::PairingReply(reply)) = WireMessage::parse(payload) else {
            panic!("expected a pairing reply, got {:?}", refusal(payload));
        };
        let request = self.pairing.take().expect("a request");
        self.awaiting = Some(request.read_reply(reply).expect("the reply opens"));
    }

    pub(crate) fn confirmation_code(&self) -> ConfirmationCode {
        self.awaiting
            .as_ref()
            .expect("the reply was read")
            .confirmation_code()
    }

    pub(crate) fn finish_pairing(&mut self, payload: &[u8]) -> ComputerGrant {
        let Ok(WireMessage::PairingGrant(sealed)) = WireMessage::parse(payload) else {
            panic!("expected a pairing grant, got {:?}", refusal(payload));
        };
        let grant = self
            .awaiting
            .take()
            .expect("the reply was read")
            .finish(sealed)
            .expect("the grant opens");
        self.push_key = Some(grant.push_key.clone());
        grant
    }

    /// A session request to the computer it paired with.
    pub(crate) fn open_session(&mut self) -> Vec<u8> {
        let computer = self.computer.expect("paired");
        let id = SessionId::generate().expect("an id");
        let (request, message) = SessionRequest::start(&self.keys, computer).expect("a request");
        self.request = Some((id, request));
        WireMessage::SessionRequest {
            session: id,
            handshake: &message,
        }
        .encode()
    }

    /// Reads the computer's answer; returns the hello to send.
    pub(crate) fn session_answer(&mut self, payload: &[u8]) -> Vec<u8> {
        let Ok(WireMessage::SessionAnswer { session, handshake }) = WireMessage::parse(payload)
        else {
            panic!("expected a session answer, got {:?}", refusal(payload));
        };
        let (id, request) = self.request.take().expect("a request");
        assert_eq!(session, id);
        let session = request.finish(handshake).expect("the answer opens");
        let mut channel = Channel::phone(session, id, self.versions.clone()).expect("a channel");
        let hello = channel.poll_transmit().unwrap().expect("the hello");
        self.channel = Some(channel);
        hello
    }

    pub(crate) fn request(&mut self, method: &str, body: &str) -> Vec<u8> {
        self.next_request += 1;
        let channel = self.channel.as_mut().expect("a session");
        channel
            .send(&Message::Request(Request {
                id: RequestId(self.next_request),
                method: method.to_owned(),
                body: Body::new(body.as_bytes().to_vec()),
            }))
            .expect("queued");
        channel.poll_transmit().unwrap().expect("a frame")
    }

    /// Sends `message` in the session.
    pub(crate) fn send(&mut self, message: &Message) -> Vec<u8> {
        let channel = self.channel.as_mut().expect("a session");
        channel.send(message).expect("queued");
        channel.poll_transmit().unwrap().expect("a frame")
    }

    /// Opens a frame of the computer's; `None` for one of another session.
    pub(crate) fn receive(&mut self, payload: &[u8]) -> Option<Received> {
        let Ok(WireMessage::SessionFrame { session, frame }) = WireMessage::parse(payload) else {
            panic!("expected a session frame, got {:?}", refusal(payload));
        };
        let channel = self.channel.as_mut()?;
        if channel.session_id() != session {
            return None;
        }
        channel.receive(frame).expect("the frame opens")
    }

    /// Whatever the phone's channel has to send, such as a pong.
    pub(crate) fn outgoing(&mut self) -> Vec<Vec<u8>> {
        let Some(channel) = self.channel.as_mut() else {
            return Vec::new();
        };
        std::iter::from_fn(|| channel.poll_transmit().ok().flatten()).collect()
    }
}

/// Whether `payload` is the computer's reply to a pairing request.
pub(crate) fn is_reply(payload: &[u8]) -> bool {
    matches!(
        WireMessage::parse(payload),
        Ok(WireMessage::PairingReply(_))
    )
}

pub(crate) fn refusal(payload: &[u8]) -> Option<Refusal> {
    match WireMessage::parse(payload).ok()? {
        WireMessage::PairingRefusal { reason, .. } => Some(Refusal::Pairing(reason)),
        WireMessage::SessionRefusal { reason, .. } => Some(Refusal::Session(reason)),
        _ => None,
    }
}
