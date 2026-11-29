//! Replacing a phone's push key from inside a session.
//!
//! The computer offers a new key but keeps sealing with the old one until the phone confirms it
//! stored the new one, and repeats the same offer in every session until then. The phone keeps
//! its previous key until a notification opens under the new one, since notifications sealed
//! before the switch may still be on their way.

use super::PushKey;
use super::message::PushMessage;
use super::notification::{PushNotification, sealed_bytes};
use crate::channel::Message;
use crate::error::{Error, FormatError};
use crate::random;

/// Names one offer so the phone's confirmation cannot be taken for another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RotationId(pub u64);

#[derive(Debug, Clone)]
pub struct PushKeyOffer {
    pub rotation: RotationId,
    pub key: PushKey,
}

/// The computer's push key for one phone, and the one it offered to replace it.
pub struct PushKeys {
    current: PushKey,
    offered: Option<PushKeyOffer>,
}

impl PushKeys {
    pub fn new(current: PushKey) -> Self {
        Self {
            current,
            offered: None,
        }
    }

    /// Restores keys saved while an offer still waited for the phone.
    pub fn restore(current: PushKey, offered: Option<PushKeyOffer>) -> Self {
        Self { current, offered }
    }

    /// The key to seal notifications with.
    pub fn current(&self) -> &PushKey {
        &self.current
    }

    pub fn offered(&self) -> Option<&PushKeyOffer> {
        self.offered.as_ref()
    }

    /// The message that offers the phone a new key: the one still waiting, if any. Save the
    /// keys before sending it, or a restart would forget a key the phone may already use.
    pub fn offer(&mut self) -> Result<Message, Error> {
        let offer = match &self.offered {
            Some(offer) => offer.clone(),
            None => {
                let offer = PushKeyOffer {
                    rotation: RotationId(u64::from_be_bytes(random::public_bytes()?)),
                    key: PushKey::generate()?,
                };
                self.offered = Some(offer.clone());
                offer
            }
        };
        Ok(Message::PushKey(offer))
    }

    /// Switches to the offered key once the phone confirms that offer. Returns whether it did.
    pub fn confirm(&mut self, rotation: RotationId) -> bool {
        match self.offered.take() {
            Some(offer) if offer.rotation == rotation => {
                self.current = offer.key;
                true
            }
            other => {
                self.offered = other;
                false
            }
        }
    }
}

/// The phone's push keys for one computer.
pub struct PushKeyRing {
    current: PushKey,
    rotation: Option<RotationId>,
    previous: Option<PushKey>,
}

impl PushKeyRing {
    /// Starts with the key from the pairing grant.
    pub fn new(key: PushKey) -> Self {
        Self {
            current: key,
            rotation: None,
            previous: None,
        }
    }

    pub fn restore(
        current: PushKey,
        rotation: Option<RotationId>,
        previous: Option<PushKey>,
    ) -> Self {
        Self {
            current,
            rotation,
            previous,
        }
    }

    pub fn current(&self) -> &PushKey {
        &self.current
    }

    pub fn rotation(&self) -> Option<RotationId> {
        self.rotation
    }

    pub fn previous(&self) -> Option<&PushKey> {
        self.previous.as_ref()
    }

    /// Takes an offered key; an offer repeated after a lost confirmation changes nothing. Save
    /// the ring, then send the returned confirmation.
    pub fn accept(&mut self, offer: PushKeyOffer) -> Message {
        if self.rotation != Some(offer.rotation) {
            let replaced = std::mem::replace(&mut self.current, offer.key);
            self.previous = Some(replaced);
            self.rotation = Some(offer.rotation);
        }
        Message::PushKeyAccepted(offer.rotation)
    }

    /// Opens a notification under the current key or, until the current key has opened one,
    /// under the previous key.
    pub fn open(&mut self, text: &str) -> Result<PushNotification, Error> {
        self.open_with(text, PushNotification::decode)
    }

    /// Opens a notification as [`open`](Self::open) does, reading every field this version
    /// knows. Use this one: it reads whatever `open` reads too.
    pub fn open_message(&mut self, text: &str) -> Result<PushMessage, Error> {
        self.open_with(text, PushMessage::decode)
    }

    fn open_with<T>(
        &mut self,
        text: &str,
        decode: fn(&[u8]) -> Result<T, FormatError>,
    ) -> Result<T, Error> {
        let sealed = sealed_bytes(text)?;
        if let Ok(plaintext) = self.current.open(&sealed) {
            self.previous = None;
            return Ok(decode(&plaintext)?);
        }
        let previous = self.previous.as_ref().ok_or(Error::PushRejected)?;
        Ok(decode(&previous.open(&sealed)?)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pairing::ComputerId;
    use crate::push::PushKind;

    fn notification(title: &str) -> PushNotification {
        PushNotification {
            kind: PushKind::Finished,
            computer: ComputerId::from_bytes([1; 16]),
            account: [2; 16],
            conversation: None,
            title: title.to_owned(),
            body: String::new(),
            collapse_id: "done".to_owned(),
            created_at_millis: 0,
        }
    }

    fn offer_of(message: Message) -> PushKeyOffer {
        match message {
            Message::PushKey(offer) => offer,
            other => panic!("expected a push key offer, got {other:?}"),
        }
    }

    fn paired() -> (PushKeys, PushKeyRing) {
        let key = PushKey::generate().unwrap();
        (PushKeys::new(key.clone()), PushKeyRing::new(key))
    }

    #[test]
    fn the_computer_keeps_its_key_until_the_phone_confirms_the_new_one() {
        let (mut computer, mut phone) = paired();
        let old = computer.current().as_bytes().to_owned();
        let offer = offer_of(computer.offer().unwrap());
        assert_eq!(computer.current().as_bytes(), &old);

        assert!(!computer.confirm(RotationId(offer.rotation.0.wrapping_add(1))));
        assert_eq!(computer.current().as_bytes(), &old);

        let Message::PushKeyAccepted(rotation) = phone.accept(offer) else {
            panic!("expected a confirmation");
        };
        assert!(computer.confirm(rotation));
        assert_eq!(computer.current().as_bytes(), phone.current().as_bytes());
        assert!(computer.offered().is_none());
    }

    #[test]
    fn an_unconfirmed_offer_is_repeated_and_accepted_once() {
        let (mut computer, mut phone) = paired();
        let first = offer_of(computer.offer().unwrap());
        let again = offer_of(computer.offer().unwrap());
        assert_eq!(first.rotation, again.rotation);
        assert_eq!(first.key.as_bytes(), again.key.as_bytes());

        phone.accept(first);
        let original = phone.previous().unwrap().as_bytes().to_owned();
        phone.accept(again);
        assert_eq!(phone.previous().unwrap().as_bytes(), &original);
    }

    #[test]
    fn the_phone_keeps_the_previous_key_until_the_new_one_opens_a_notification() {
        let (mut computer, mut phone) = paired();
        let sealed_before = notification("before").seal(computer.current()).unwrap();
        let Message::PushKeyAccepted(rotation) = phone.accept(offer_of(computer.offer().unwrap()))
        else {
            panic!("expected a confirmation");
        };
        assert!(computer.confirm(rotation));

        let late_old = notification("late")
            .seal(&phone.previous().unwrap().clone())
            .unwrap();
        assert_eq!(phone.open(&sealed_before).unwrap().title, "before");
        let sealed_after = notification("after").seal(computer.current()).unwrap();
        assert_eq!(phone.open(&sealed_after).unwrap().title, "after");
        assert!(phone.previous().is_none());
        assert!(matches!(phone.open(&late_old), Err(Error::PushRejected)));
    }

    #[test]
    fn a_notification_under_neither_key_is_rejected() {
        let (_, mut phone) = paired();
        let stranger = PushKey::generate().unwrap();
        let sealed = notification("x").seal(&stranger).unwrap();
        assert!(matches!(phone.open(&sealed), Err(Error::PushRejected)));
    }
}
