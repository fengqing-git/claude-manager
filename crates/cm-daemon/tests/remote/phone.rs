//! A phone made of `cm_remote`'s phone side, and the relay's frames around what it sends.

use cm_remote::api::protocol_versions;
use cm_remote::{
    AwaitingGrant, Body, Channel, ComputerGrant, DeviceId, Message, PairingInvite, PairingRequest,
    PhoneHello, Platform, PublicKey, Received, Request, RequestId, Response, SessionId,
    SessionRequest, StaticKeypair, WireMessage,
};
use futures::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message as Ws;

use super::front::Socket;

pub const NAME: &str = "Zoe 的 iPhone";

/// The relay's side of the computer's socket.
pub struct Relay {
    pub socket: Socket,
    pub computer: DeviceId,
}

impl Relay {
    pub async fn hello(&mut self) {
        let mut hello = vec![0x00, 1];
        hello.extend_from_slice(self.computer.as_bytes());
        hello.extend_from_slice(&65_536u32.to_be_bytes());
        hello.extend_from_slice(&60u16.to_be_bytes());
        self.send(hello).await;
        self.send(vec![0x02]).await;
    }

    /// The relay says a phone came online or went.
    pub async fn presence(&mut self, device: DeviceId, is_online: bool) {
        let mut frame = vec![0x02];
        frame.extend_from_slice(device.as_bytes());
        frame.extend_from_slice(&[u8::from(is_online), 2]);
        self.send(frame).await;
    }

    /// The relay says a phone signed in to the member with a sign-in code.
    pub async fn new_phone(&mut self, device: DeviceId, name: &str) {
        let mut frame = vec![0x04];
        frame.extend_from_slice(device.as_bytes());
        frame.push(2);
        frame.extend_from_slice(name.as_bytes());
        self.send(frame).await;
    }

    pub async fn send(&mut self, frame: Vec<u8>) {
        self.socket.send(Ws::Binary(frame.into())).await.unwrap();
    }

    pub async fn deliver(&mut self, from: DeviceId, payload: &[u8]) {
        let mut frame = vec![0x01];
        frame.extend_from_slice(from.as_bytes());
        frame.extend_from_slice(&1u32.to_be_bytes());
        frame.extend_from_slice(payload);
        self.send(frame).await;
    }

    /// The next frame the computer sent: a data frame's destination and payload, or a frame
    /// for the relay (`None` as destination). `None` once the socket closed.
    pub async fn next(&mut self) -> Option<(Option<DeviceId>, Vec<u8>)> {
        loop {
            match self.socket.next().await? {
                Ok(Ws::Binary(bytes)) => {
                    let bytes = bytes.to_vec();
                    if bytes[0] == 0x01 {
                        let mut to = [0u8; 16];
                        to.copy_from_slice(&bytes[1..17]);
                        return Some((Some(DeviceId::from_bytes(to)), bytes[21..].to_vec()));
                    }
                    return Some((None, bytes));
                }
                Ok(Ws::Close(_)) | Err(_) => return None,
                Ok(_) => {}
            }
        }
    }

    pub async fn next_data(&mut self) -> Vec<u8> {
        loop {
            if let (Some(_), payload) = self.next().await.expect("the socket stays open") {
                return payload;
            }
        }
    }
}

pub struct Phone {
    pub device: DeviceId,
    keys: StaticKeypair,
    computer: Option<PublicKey>,
    pairing: Option<PairingRequest>,
    awaiting: Option<AwaitingGrant>,
    request: Option<(SessionId, SessionRequest)>,
    channel: Option<Channel>,
    next_request: u64,
    /// The key the computer seals this phone's notifications with, once paired.
    pub push_key: Option<cm_remote::PushKey>,
}

impl Phone {
    pub fn new(device: u8) -> Self {
        Self {
            device: DeviceId::from_bytes([device; 16]),
            keys: StaticKeypair::generate().unwrap(),
            computer: None,
            pairing: None,
            awaiting: None,
            request: None,
            channel: None,
            next_request: 0,
            push_key: None,
        }
    }

    pub fn scan(&mut self, qr: &str, server: &str) -> Vec<u8> {
        let invite = PairingInvite::decode(qr, &[server]).unwrap();
        let hello = PhoneHello {
            device_name: NAME.to_owned(),
            platform: Platform::Ios,
            app_version: "1.0.3".to_owned(),
            protocol_versions: protocol_versions(),
        };
        let (request, message) = PairingRequest::start(&self.keys, invite.offer(), &hello).unwrap();
        self.computer = Some(invite.offer().computer_key());
        self.pairing = Some(request);
        WireMessage::PairingRequest(&message).encode()
    }

    /// Gives the pairing request up before the computer answered, whether or not its reply
    /// came.
    pub fn withdraw(&mut self) -> Vec<u8> {
        if let Some(awaiting) = self.awaiting.take() {
            return awaiting.withdraw();
        }
        self.pairing.take().unwrap().withdraw()
    }

    /// The computer's reply, which it sends as soon as it reads the request.
    pub fn read_reply(&mut self, payload: &[u8]) {
        let Ok(WireMessage::PairingReply(reply)) = WireMessage::parse(payload) else {
            panic!("a pairing reply");
        };
        let request = self.pairing.take().unwrap();
        self.awaiting = Some(request.read_reply(reply).unwrap());
    }

    /// The six digits this phone shows once it read the computer's reply, as `check` writes them.
    pub fn check(&self) -> String {
        let code = self.awaiting.as_ref().unwrap().confirmation_code();
        format!("{:06}", code.value())
    }

    pub fn finish_pairing(&mut self, payload: &[u8]) -> ComputerGrant {
        let Ok(WireMessage::PairingGrant(sealed)) = WireMessage::parse(payload) else {
            panic!("a pairing grant");
        };
        let grant = self.awaiting.take().unwrap().finish(sealed).unwrap();
        self.push_key = Some(grant.push_key.clone());
        grant
    }

    pub fn open_session(&mut self) -> Vec<u8> {
        let id = SessionId::generate().unwrap();
        let (request, message) = SessionRequest::start(&self.keys, self.computer.unwrap()).unwrap();
        self.request = Some((id, request));
        WireMessage::SessionRequest {
            session: id,
            handshake: &message,
        }
        .encode()
    }

    pub fn session_answer(&mut self, payload: &[u8]) -> Vec<u8> {
        let Ok(WireMessage::SessionAnswer { handshake, .. }) = WireMessage::parse(payload) else {
            panic!("a session answer");
        };
        let (id, request) = self.request.take().unwrap();
        let session = request.finish(handshake).unwrap();
        let mut channel = Channel::phone(session, id, protocol_versions()).unwrap();
        let hello = channel.poll_transmit().unwrap().unwrap();
        self.channel = Some(channel);
        hello
    }

    pub fn receive(&mut self, payload: &[u8]) -> Option<Received> {
        let Ok(WireMessage::SessionFrame { frame, .. }) = WireMessage::parse(payload) else {
            return None;
        };
        self.channel.as_mut()?.receive(frame).unwrap()
    }

    /// Whatever the channel has to send of its own accord, such as a pong.
    #[allow(dead_code, reason = "only tests that exchange much answer pings")]
    pub fn outgoing(&mut self) -> Vec<Vec<u8>> {
        let Some(channel) = self.channel.as_mut() else {
            return Vec::new();
        };
        std::iter::from_fn(|| channel.poll_transmit().ok().flatten()).collect()
    }

    /// The id the last request went out under.
    #[allow(
        dead_code,
        reason = "only tests that ask several things at once read it"
    )]
    pub fn last_request(&self) -> RequestId {
        RequestId(self.next_request)
    }

    pub fn request(&mut self, method: &str, body: &str) -> Vec<u8> {
        self.next_request += 1;
        let channel = self.channel.as_mut().unwrap();
        channel
            .send(&Message::Request(Request {
                id: RequestId(self.next_request),
                method: method.to_owned(),
                body: Body::new(body.as_bytes().to_vec()),
            }))
            .unwrap();
        channel.poll_transmit().unwrap().unwrap()
    }
}

/// Pairs, opens a session and calls `computer.get` through `relay`.
pub async fn connect(relay: &mut Relay, phone: &mut Phone) -> Response {
    relay.deliver(phone.device, &phone.open_session()).await;
    let answer = relay.next_data().await;
    let hello = phone.session_answer(&answer);
    relay.deliver(phone.device, &hello).await;
    let agreement = relay.next_data().await;
    assert!(matches!(
        phone.receive(&agreement),
        Some(Received::Established { .. })
    ));
    let request = phone.request("computer.get", r#"{"chat":{"protocol":1}}"#);
    relay.deliver(phone.device, &request).await;
    loop {
        let payload = relay.next_data().await;
        if let Some(Received::Message(Message::Response(response))) = phone.receive(&payload) {
            return response;
        }
    }
}
