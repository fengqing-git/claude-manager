//! The keychain item `remote:pairings`: this computer's identity key and every paired phone's
//! keys and switches, and whether phone remote control was turned off, as one JSON document. One
//! write is one whole change of who is paired and what each may do, and deleting it voids every
//! pairing.

use std::collections::BTreeMap;
use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use cm_proto::MAX_PAIRED_PHONES;
use cm_remote::{
    ComputerId, DeviceId, KEY_LEN, PublicKey, PushKey, PushKeyOffer, PushKeys, RotationId,
    StaticKeypair,
};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::{Zeroize, Zeroizing};

use super::switches::Switches;

/// 2 added the switches, `signedInForPairing` and `isOff`; a document of 1 is read as
/// [`Switches::BEFORE_KEPT`], never more.
const VERSION: u32 = 2;
const FIRST_VERSION: u32 = 1;
/// More than the five phones the platform's item holds take.
const ENCODED_CAPACITY: usize = 16 * 1024;

pub(crate) type PhoneId = Uuid;

/// Who is paired with this computer, for the member `user_id`.
pub(crate) struct Pairings {
    pub(crate) user_id: String,
    pub(crate) computer_id: ComputerId,
    pub(crate) identity: StaticKeypair,
    /// Keys the collapse ids of push notifications.
    pub(crate) collapse_salt: Zeroizing<[u8; KEY_LEN]>,
    pub(crate) phones: BTreeMap<PhoneId, PairedKeys>,
    /// The person turned phone remote control off. The preference in the database says so too,
    /// but only turning it on here, after the system verified the person, counts.
    pub(crate) is_off: bool,
}

pub(crate) struct PairedKeys {
    pub(crate) device: DeviceId,
    pub(crate) public_key: PublicKey,
    /// The lowest wire version this phone may use: the one it paired with, or higher since.
    pub(crate) wire_floor: u8,
    /// The lowest protocol version a session with it may agree on.
    pub(crate) protocol_floor: u16,
    pub(crate) push: PushKeys,
    pub(crate) rotated_at: Timestamp,
    pub(crate) switches: Switches,
    /// The phone signed in to the member with the QR code it paired with: it was not one of the
    /// member's devices before. A pairing no session confirms has it removed from the member.
    pub(crate) signed_in_for_pairing: bool,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum PairingsError {
    #[error("the stored pairings are not readable")]
    Unreadable(#[source] serde_json::Error),
    #[error("the stored pairings could not be written")]
    Unwritable(#[source] serde_json::Error),
    #[error("the stored pairings hold an invalid {0}")]
    Invalid(&'static str),
    #[error("the system could not make a key")]
    Random(#[source] cm_remote::Error),
}

impl Pairings {
    /// A new identity for `user_id`, with no phones yet.
    pub(crate) fn create(user_id: String) -> Result<Self, PairingsError> {
        let mut salt = Zeroizing::new([0u8; KEY_LEN]);
        getrandom::fill(salt.as_mut_slice())
            .map_err(|error| PairingsError::Random(cm_remote::Error::Random(error)))?;
        Ok(Self {
            user_id,
            computer_id: ComputerId::generate().map_err(PairingsError::Random)?,
            identity: StaticKeypair::generate().map_err(PairingsError::Random)?,
            collapse_salt: salt,
            phones: BTreeMap::new(),
            is_off: false,
        })
    }

    pub(crate) fn phone_by_key(&self, key: &PublicKey) -> Option<(PhoneId, &PairedKeys)> {
        self.phones
            .iter()
            .find(|(_, phone)| phone.public_key == *key)
            .map(|(id, phone)| (*id, phone))
    }

    pub(crate) fn phone_by_device(&self, device: DeviceId) -> Option<(PhoneId, &PairedKeys)> {
        self.phones
            .iter()
            .find(|(_, phone)| phone.device == device)
            .map(|(id, phone)| (*id, phone))
    }

    /// A copy to change and write; the original stays as it was until the write succeeded.
    pub(crate) fn duplicate(&self) -> Result<Self, PairingsError> {
        Self::decode(&self.encode()?)
    }

    pub(crate) fn encode(&self) -> Result<Zeroizing<Vec<u8>>, PairingsError> {
        let document = Document {
            v: VERSION,
            user_id: self.user_id.clone(),
            computer_id: encode(self.computer_id.as_bytes()),
            identity: encode(self.identity.private_bytes()),
            collapse_salt: encode(self.collapse_salt.as_slice()),
            is_off: self.is_off,
            phones: self
                .phones
                .iter()
                .map(|(id, phone)| (id.to_string(), PhoneDocument::from(phone)))
                .collect(),
        };
        let mut bytes = Zeroizing::new(Vec::with_capacity(ENCODED_CAPACITY));
        serde_json::to_writer(&mut *bytes, &document).map_err(PairingsError::Unwritable)?;
        Ok(bytes)
    }

    pub(crate) fn decode(bytes: &[u8]) -> Result<Self, PairingsError> {
        let document: Document =
            serde_json::from_slice(bytes).map_err(PairingsError::Unreadable)?;
        if document.v != VERSION && document.v != FIRST_VERSION {
            return Err(PairingsError::Invalid("version"));
        }
        let is_first = document.v == FIRST_VERSION;
        if is_first && document.is_off {
            return Err(PairingsError::Invalid("version"));
        }
        if document.user_id.is_empty() || document.user_id.len() > 128 {
            return Err(PairingsError::Invalid("member"));
        }
        if document.phones.len() > MAX_PAIRED_PHONES {
            return Err(PairingsError::Invalid("number of phones"));
        }
        let identity = decode::<KEY_LEN>(&document.identity, "identity key")?;
        let salt = decode::<KEY_LEN>(&document.collapse_salt, "salt")?;
        let computer_id = decode::<16>(&document.computer_id, "computer id")?;
        let mut phones = BTreeMap::new();
        for (id, phone) in &document.phones {
            let id = Uuid::parse_str(id).map_err(|_| PairingsError::Invalid("phone id"))?;
            phones.insert(id, phone.keys(is_first)?);
        }
        Ok(Self {
            user_id: document.user_id.clone(),
            computer_id: ComputerId::from_bytes(*computer_id),
            identity: StaticKeypair::from_private_bytes(identity.as_slice())
                .map_err(|_| PairingsError::Invalid("identity key"))?,
            collapse_salt: salt,
            phones,
            is_off: document.is_off,
        })
    }
}

/// Names no key, salt or member.
impl fmt::Debug for Pairings {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Pairings")
            .field("phones", &self.phones.len())
            .field("is_off", &self.is_off)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for PairedKeys {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PairedKeys")
            .field("device", &self.device)
            .field("wire_floor", &self.wire_floor)
            .field("protocol_floor", &self.protocol_floor)
            .field("switches", &self.switches)
            .finish_non_exhaustive()
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Document {
    v: u32,
    user_id: String,
    computer_id: String,
    identity: String,
    collapse_salt: String,
    #[serde(default, skip_serializing_if = "is_false")]
    is_off: bool,
    phones: BTreeMap<String, PhoneDocument>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PhoneDocument {
    device_id: String,
    public_key: String,
    wire_floor: u8,
    protocol_floor: u16,
    push: PushDocument,
    /// Required from version 2 on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    switches: Option<SwitchesDocument>,
    #[serde(default, skip_serializing_if = "is_false")]
    signed_in_for_pairing: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SwitchesDocument {
    send: bool,
    answer: bool,
    full_access: bool,
    /// Written only while on, so that an older daemon still reads every other pairing.
    #[serde(default, skip_serializing_if = "is_false")]
    start_stop: bool,
    /// Likewise.
    #[serde(default, skip_serializing_if = "is_false")]
    terminal: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PushDocument {
    current: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    offered: Option<OfferDocument>,
    rotated_at: Timestamp,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OfferDocument {
    rotation: u64,
    key: String,
}

impl Drop for Document {
    fn drop(&mut self) {
        self.identity.zeroize();
        self.collapse_salt.zeroize();
    }
}

impl Drop for PushDocument {
    fn drop(&mut self) {
        self.current.zeroize();
    }
}

impl Drop for OfferDocument {
    fn drop(&mut self) {
        self.key.zeroize();
    }
}

impl From<&PairedKeys> for PhoneDocument {
    fn from(phone: &PairedKeys) -> Self {
        Self {
            device_id: phone.device.to_string(),
            public_key: encode(phone.public_key.as_bytes()),
            wire_floor: phone.wire_floor,
            protocol_floor: phone.protocol_floor,
            push: PushDocument {
                current: encode(phone.push.current().as_bytes()),
                offered: phone.push.offered().map(|offer| OfferDocument {
                    rotation: offer.rotation.0,
                    key: encode(offer.key.as_bytes()),
                }),
                rotated_at: phone.rotated_at,
            },
            switches: Some(SwitchesDocument {
                send: phone.switches.can_send,
                answer: phone.switches.can_answer,
                full_access: phone.switches.can_full_access,
                start_stop: phone.switches.can_start_stop,
                terminal: phone.switches.can_terminal,
            }),
            signed_in_for_pairing: phone.signed_in_for_pairing,
        }
    }
}

impl PhoneDocument {
    fn keys(&self, is_first_version: bool) -> Result<PairedKeys, PairingsError> {
        if self.wire_floor == 0 || self.protocol_floor == 0 {
            return Err(PairingsError::Invalid("version floor"));
        }
        let switches = match (&self.switches, is_first_version) {
            (None, true) => Switches::BEFORE_KEPT,
            (Some(switches), false) => Switches {
                can_send: switches.send,
                can_answer: switches.answer,
                can_full_access: switches.full_access,
                can_start_stop: switches.start_stop,
                can_terminal: switches.terminal,
            },
            _ => return Err(PairingsError::Invalid("switches")),
        };
        if is_first_version && self.signed_in_for_pairing {
            return Err(PairingsError::Invalid("switches"));
        }
        let public_key = decode::<KEY_LEN>(&self.public_key, "public key")?;
        let current = decode::<KEY_LEN>(&self.push.current, "push key")?;
        let offered = match &self.push.offered {
            Some(offer) => Some(PushKeyOffer {
                rotation: RotationId(offer.rotation),
                key: push_key(&*decode::<KEY_LEN>(&offer.key, "push key")?)?,
            }),
            None => None,
        };
        Ok(PairedKeys {
            device: DeviceId::parse(&self.device_id)
                .map_err(|_| PairingsError::Invalid("device id"))?,
            public_key: PublicKey::from_bytes(public_key.as_slice())
                .map_err(|_| PairingsError::Invalid("public key"))?,
            wire_floor: self.wire_floor,
            protocol_floor: self.protocol_floor,
            push: PushKeys::restore(push_key(&current)?, offered),
            rotated_at: self.push.rotated_at,
            switches,
            signed_in_for_pairing: self.signed_in_for_pairing,
        })
    }
}

fn is_false(value: &bool) -> bool {
    !value
}

fn push_key(bytes: &[u8; KEY_LEN]) -> Result<PushKey, PairingsError> {
    PushKey::from_bytes(bytes).map_err(|_| PairingsError::Invalid("push key"))
}

fn encode(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn decode<const N: usize>(
    text: &str,
    what: &'static str,
) -> Result<Zeroizing<[u8; N]>, PairingsError> {
    let mut bytes = Zeroizing::new([0u8; N]);
    // Base64 of N bytes is never longer than this; a longer text is not one of ours.
    if text.len() > N.div_ceil(3) * 4 {
        return Err(PairingsError::Invalid(what));
    }
    let mut buffer = Zeroizing::new([0u8; 64]);
    let written = URL_SAFE_NO_PAD
        .decode_slice(text, buffer.as_mut_slice())
        // Its error names the offending character, a piece of the key.
        .map_err(|_: base64::DecodeSliceError| PairingsError::Invalid(what))?;
    if written != N {
        return Err(PairingsError::Invalid(what));
    }
    bytes.copy_from_slice(&buffer[..N]);
    Ok(bytes)
}

#[cfg(test)]
#[path = "secrets_tests.rs"]
mod tests;
