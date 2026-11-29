//! What a computer's QR code carries: the server to sign the phone in with, a one-time sign-in
//! code, the computer's device id at the relay, and the [`PairingOffer`].
//!
//! The text is `CMI2:` and then, in RFC 4648 base32 without padding,
//!
//! `computer_device: 16 | computer_key: 32 | secret: 32 | sign_in_code: 32 | server: 1..=128`
//!
//! where the sign-in code is the 32 bytes behind the server's `cmp_` text and the server is its
//! base URL in ASCII.
//!
//! Every character is one that a QR code's alphanumeric mode holds (upper case, digits, `:`), so
//! an encoder picks that mode: 8.8 bits per byte of data, against 10.7 for base64 in byte mode,
//! which keeps the code a version smaller. Decoding ignores case, so a scanner or a keyboard that
//! changes it does no harm, and there are no spaces for a scanner to trim. A newer layout gets a
//! new number after `CMI`, so an older phone can say it needs updating rather than that the code
//! is damaged. So does a new pairing handshake: `CMI1` had the same layout and the first one, so
//! a phone that only speaks that says it needs updating before it signs in with the code.

use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use zeroize::Zeroizing;

use super::{PairingOffer, SECRET_LEN, base32};
use crate::codec::Writer;
use crate::device::DeviceId;
use crate::error::InviteError;
use crate::keys::{KEY_LEN, PublicKey};

/// The longest server base URL an invite carries.
pub const MAX_SERVER_LEN: usize = 128;

const FAMILY: &str = "CMI";
const VERSION: u8 = 2;
const SEPARATOR: char = ':';
const PREFIX: &str = "CMI2:";
const DEVICE_LEN: usize = 16;
const CODE_PREFIX: &str = "cmp_";
const CODE_LEN: usize = 32;
const CODE_TEXT_LEN: usize = 43;
const FIXED_LEN: usize = DEVICE_LEN + KEY_LEN + SECRET_LEN + CODE_LEN;
const MAX_LEN: usize = FIXED_LEN + MAX_SERVER_LEN;
/// The longest text [`PairingInvite::encode`] returns.
pub const MAX_INVITE_LEN: usize = PREFIX.len() + base32::encoded_len(MAX_LEN);

/// Made by the computer for one pairing and read by the phone, which signs in with it and then
/// pairs with its [`PairingOffer`].
pub struct PairingInvite {
    server: String,
    sign_in_code: Zeroizing<[u8; CODE_LEN]>,
    computer_device: DeviceId,
    offer: PairingOffer,
}

impl PairingInvite {
    /// `server` is the server's base URL, such as `https://example.com`, exactly as the phone's
    /// list of allowed servers spells it; `sign_in_code` is the `cmp_` text the server issued.
    pub fn new(
        server: &str,
        sign_in_code: &str,
        computer_device: DeviceId,
        offer: PairingOffer,
    ) -> Result<Self, InviteError> {
        check_server(server.as_bytes())?;
        Ok(Self {
            server: server.to_owned(),
            sign_in_code: parse_sign_in_code(sign_in_code)?,
            computer_device,
            offer,
        })
    }

    /// Reads a scanned or pasted invite, which the phone may only use when it names one of
    /// `allowed_servers`: otherwise anyone's QR code could point the phone at their own server.
    pub fn decode(text: &str, allowed_servers: &[&str]) -> Result<Self, InviteError> {
        let invite = Self::parse(text)?;
        if !allowed_servers
            .iter()
            .any(|allowed| *allowed == invite.server)
        {
            return Err(InviteError::ServerNotAllowed);
        }
        Ok(invite)
    }

    /// The text to draw as a QR code.
    pub fn encode(&self) -> Zeroizing<String> {
        let mut bytes = Writer::with_capacity(FIXED_LEN + self.server.len());
        bytes.bytes(self.computer_device.as_bytes());
        bytes.bytes(self.offer.computer_key().as_bytes());
        bytes.bytes(self.offer.secret());
        bytes.bytes(self.sign_in_code.as_slice());
        bytes.bytes(self.server.as_bytes());
        let bytes = bytes.into_bytes();
        let mut text = Zeroizing::new(String::with_capacity(
            PREFIX.len() + base32::encoded_len(bytes.len()),
        ));
        text.push_str(PREFIX);
        base32::encode_into(&bytes, &mut text);
        text
    }

    pub fn server(&self) -> &str {
        &self.server
    }

    /// The `cmp_` text to redeem at the server, once.
    pub fn sign_in_code(&self) -> Zeroizing<String> {
        let mut encoded = Zeroizing::new([0u8; CODE_TEXT_LEN]);
        let written = URL_SAFE_NO_PAD
            .encode_slice(self.sign_in_code.as_slice(), encoded.as_mut_slice())
            .expect("43 characters hold the base64 of 32 bytes");
        let mut text = Zeroizing::new(String::with_capacity(CODE_PREFIX.len() + CODE_TEXT_LEN));
        text.push_str(CODE_PREFIX);
        text.extend(encoded[..written].iter().map(|byte| char::from(*byte)));
        text
    }

    /// The device the server must name as the phone's paired computer when it redeems the
    /// sign-in code.
    pub fn computer_device(&self) -> DeviceId {
        self.computer_device
    }

    pub fn offer(&self) -> &PairingOffer {
        &self.offer
    }

    fn parse(text: &str) -> Result<Self, InviteError> {
        let text = text.trim();
        if text.len() > MAX_INVITE_LEN {
            return Err(InviteError::TooLong {
                limit: MAX_INVITE_LEN,
                actual: text.len(),
            });
        }
        let bytes = base32::decode(strip_prefix(text)?).ok_or(InviteError::Damaged)?;
        let (computer_device, rest) = split::<DEVICE_LEN>(&bytes)?;
        let (computer_key, rest) = split::<KEY_LEN>(rest)?;
        let (secret, rest) = split::<SECRET_LEN>(rest)?;
        let (sign_in_code, server) = split::<CODE_LEN>(rest)?;
        check_server(server)?;
        Ok(Self {
            server: server.iter().map(|byte| char::from(*byte)).collect(),
            sign_in_code: wiped(sign_in_code),
            computer_device: DeviceId::from_bytes(*computer_device),
            offer: PairingOffer::from_parts(PublicKey::from_array(*computer_key), wiped(secret)),
        })
    }
}

/// Leaves the secret and the sign-in code out.
impl fmt::Debug for PairingInvite {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PairingInvite")
            .field("server", &self.server)
            .field("computer_device", &self.computer_device)
            .field("offer", &self.offer)
            .finish_non_exhaustive()
    }
}

fn strip_prefix(text: &str) -> Result<&str, InviteError> {
    let (family, rest) = text
        .split_at_checked(FAMILY.len())
        .ok_or(InviteError::NotAnInvite)?;
    if !family.eq_ignore_ascii_case(FAMILY) {
        return Err(InviteError::NotAnInvite);
    }
    let (version, encoded) = rest.split_once(SEPARATOR).ok_or(InviteError::NotAnInvite)?;
    let is_number = !version.is_empty()
        && !version.starts_with('0')
        && version.bytes().all(|byte| byte.is_ascii_digit());
    match version.parse::<u8>() {
        Ok(VERSION) if is_number => Ok(encoded),
        Ok(other) if is_number => Err(InviteError::UnsupportedVersion(other)),
        _ => Err(InviteError::NotAnInvite),
    }
}

fn split<const N: usize>(bytes: &[u8]) -> Result<(&[u8; N], &[u8]), InviteError> {
    bytes.split_first_chunk().ok_or(InviteError::Damaged)
}

/// Copies `bytes` straight into wiped memory, leaving no copy on the stack.
fn wiped<const N: usize>(bytes: &[u8; N]) -> Zeroizing<[u8; N]> {
    let mut copy = Zeroizing::new([0u8; N]);
    copy.copy_from_slice(bytes);
    copy
}

/// An http or https base URL in plain ASCII, with nothing that could smuggle in a user name,
/// a query or a fragment.
fn check_server(server: &[u8]) -> Result<(), InviteError> {
    let host_and_path = server
        .strip_prefix(b"https://")
        .or_else(|| server.strip_prefix(b"http://"));
    let is_valid = server.len() <= MAX_SERVER_LEN
        && host_and_path.is_some_and(|rest| {
            !rest.is_empty()
                && !rest.starts_with(b"/")
                && !rest.ends_with(b"/")
                && rest.iter().all(|byte| {
                    byte.is_ascii_alphanumeric()
                        || matches!(byte, b'-' | b'.' | b'_' | b'~' | b':' | b'/' | b'[' | b']')
                })
        });
    if is_valid {
        Ok(())
    } else {
        Err(InviteError::Field("the server"))
    }
}

fn parse_sign_in_code(text: &str) -> Result<Zeroizing<[u8; CODE_LEN]>, InviteError> {
    const WHAT: &str = "the sign-in code";
    let encoded = text
        .strip_prefix(CODE_PREFIX)
        .ok_or(InviteError::Field(WHAT))?;
    let is_base64url = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_');
    if encoded.len() != CODE_TEXT_LEN || !encoded.bytes().all(is_base64url) {
        return Err(InviteError::Field(WHAT));
    }
    let mut code = Zeroizing::new([0u8; CODE_LEN]);
    let written = URL_SAFE_NO_PAD
        .decode_slice(encoded, code.as_mut_slice())
        // Its error names the offending character, a piece of the secret.
        .map_err(|_: base64::DecodeSliceError| InviteError::Field(WHAT))?;
    if written != CODE_LEN {
        return Err(InviteError::Field(WHAT));
    }
    Ok(code)
}

#[cfg(test)]
#[path = "invite_tests.rs"]
mod tests;
