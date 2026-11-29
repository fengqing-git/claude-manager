//! What the phone says about itself when it asks to pair, and what the computer grants it. Both
//! travel encrypted inside the pairing handshake.

use std::fmt;

use zeroize::Zeroizing;

use crate::codec::{Fields, Writer, write_hex};
use crate::error::{Error, FormatError};
use crate::push::PushKey;
use crate::random;
use crate::text::{Text, check_text};
use crate::version::ProtocolVersions;

/// The most a hello or a grant may take, leaving room for fields a newer version adds.
pub const MAX_PAIRING_PAYLOAD_LEN: usize = 1024;
pub const MAX_NAME_LEN: usize = 64;
pub const MAX_APP_VERSION_LEN: usize = 32;
/// A [`ComputerId`] written out: 32 lowercase hexadecimal digits, nothing else.
pub const COMPUTER_ID_TEXT_LEN: usize = 2 * COMPUTER_ID_LEN;
const COMPUTER_ID_LEN: usize = 16;

const DEVICE_NAME: u8 = 1;
const PLATFORM: u8 = 2;
const APP_VERSION: u8 = 3;
const PROTOCOL_VERSIONS: u8 = 4;

const COMPUTER_NAME: u8 = 1;
const PUSH_KEY: u8 = 2;
const PROTOCOL_VERSION: u8 = 3;
const COMPUTER_ID: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Ios,
    Android,
    /// A platform added by a newer phone app.
    Other(u8),
}

impl Platform {
    fn code(self) -> u8 {
        match self {
            Self::Ios => 1,
            Self::Android => 2,
            Self::Other(code) => code,
        }
    }

    fn from_code(code: u8) -> Self {
        match code {
            1 => Self::Ios,
            2 => Self::Android,
            other => Self::Other(other),
        }
    }
}

/// Shown to the person at the computer before they allow the pairing. Its `Debug` output leaves
/// the name out.
#[derive(Clone, PartialEq, Eq)]
pub struct PhoneHello {
    pub device_name: String,
    pub platform: Platform,
    pub app_version: String,
    pub protocol_versions: ProtocolVersions,
}

impl PhoneHello {
    pub(crate) fn encode(&self) -> Result<Zeroizing<Vec<u8>>, FormatError> {
        check_text(
            &self.device_name,
            Text::Name,
            MAX_NAME_LEN,
            "the device name",
        )?;
        check_text(
            &self.app_version,
            Text::Token,
            MAX_APP_VERSION_LEN,
            "the app version",
        )?;
        if self.platform.code() == 0 {
            return Err(FormatError::Value("the platform"));
        }
        let mut writer = Writer::with_capacity(MAX_PAIRING_PAYLOAD_LEN);
        writer.field(DEVICE_NAME, self.device_name.as_bytes())?;
        writer.field_u8(PLATFORM, self.platform.code())?;
        writer.field(APP_VERSION, self.app_version.as_bytes())?;
        writer.field(PROTOCOL_VERSIONS, &self.protocol_versions.encode())?;
        Ok(writer.into_bytes())
    }

    pub(crate) fn decode(bytes: &[u8]) -> Result<Self, FormatError> {
        within_limit(bytes)?;
        let known = [DEVICE_NAME, PLATFORM, APP_VERSION, PROTOCOL_VERSIONS];
        let fields = Fields::parse(bytes, &known)?;
        let platform = fields.required(PLATFORM, "the platform")?.u8()?;
        if platform == 0 {
            return Err(FormatError::Value("the platform"));
        }
        Ok(Self {
            device_name: fields
                .required(DEVICE_NAME, "the device name")?
                .text(Text::Name, MAX_NAME_LEN)?,
            platform: Platform::from_code(platform),
            app_version: fields
                .required(APP_VERSION, "the app version")?
                .text(Text::Token, MAX_APP_VERSION_LEN)?,
            protocol_versions: ProtocolVersions::decode(
                fields
                    .required(PROTOCOL_VERSIONS, "the protocol versions")?
                    .bytes(),
            )?,
        })
    }
}

/// Names one computer for as long as it keeps its keys, so a phone paired with several can tell
/// their notifications apart.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ComputerId([u8; COMPUTER_ID_LEN]);

impl ComputerId {
    pub fn generate() -> Result<Self, Error> {
        random::public_bytes().map(Self)
    }

    pub const fn from_bytes(bytes: [u8; COMPUTER_ID_LEN]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; COMPUTER_ID_LEN] {
        &self.0
    }

    /// Reads the only way this id is written where others can see it ([`Display`](fmt::Display)):
    /// 32 lowercase hexadecimal digits. Upper case, hyphens and anything else are refused, so
    /// that one computer never goes by two names.
    pub fn parse(text: &str) -> Result<Self, FormatError> {
        const WHAT: &str = "a computer id";
        if text.len() != COMPUTER_ID_TEXT_LEN {
            return Err(FormatError::Length {
                what: WHAT,
                actual: text.len(),
            });
        }
        let mut bytes = [0u8; COMPUTER_ID_LEN];
        let (pairs, _) = text.as_bytes().as_chunks::<2>();
        for (byte, [high, low]) in bytes.iter_mut().zip(pairs) {
            let (Some(high), Some(low)) = (lower_hex(*high), lower_hex(*low)) else {
                return Err(FormatError::Text(WHAT));
            };
            *byte = (high << 4) | low;
        }
        Ok(Self(bytes))
    }
}

/// 32 lowercase hexadecimal digits, as a push's collapse id begins.
impl fmt::Display for ComputerId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_hex(formatter, &self.0)
    }
}

impl fmt::Debug for ComputerId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "ComputerId(")?;
        write_hex(formatter, &self.0)?;
        write!(formatter, ")")
    }
}

fn lower_hex(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        _ => None,
    }
}

/// What a newly paired phone needs from its computer. Its `Debug` output leaves the key out.
#[derive(Debug)]
pub struct ComputerGrant {
    pub computer_name: String,
    pub computer_id: ComputerId,
    /// One of the versions the phone's hello listed.
    pub protocol_version: u16,
    pub push_key: PushKey,
}

impl ComputerGrant {
    pub(crate) fn encode(&self) -> Result<Zeroizing<Vec<u8>>, FormatError> {
        check_text(
            &self.computer_name,
            Text::Name,
            MAX_NAME_LEN,
            "the computer name",
        )?;
        if self.protocol_version == 0 {
            return Err(FormatError::Value("the protocol version"));
        }
        let mut writer = Writer::with_capacity(MAX_PAIRING_PAYLOAD_LEN);
        writer.field(COMPUTER_NAME, self.computer_name.as_bytes())?;
        writer.field(PUSH_KEY, self.push_key.as_bytes())?;
        writer.field_u16(PROTOCOL_VERSION, self.protocol_version)?;
        writer.field(COMPUTER_ID, &self.computer_id.0)?;
        Ok(writer.into_bytes())
    }

    pub(crate) fn decode(bytes: &[u8]) -> Result<Self, FormatError> {
        within_limit(bytes)?;
        let known = [COMPUTER_NAME, PUSH_KEY, PROTOCOL_VERSION, COMPUTER_ID];
        let fields = Fields::parse(bytes, &known)?;
        let protocol_version = fields
            .required(PROTOCOL_VERSION, "the protocol version")?
            .u16()?;
        if protocol_version == 0 {
            return Err(FormatError::Value("the protocol version"));
        }
        Ok(Self {
            computer_name: fields
                .required(COMPUTER_NAME, "the computer name")?
                .text(Text::Name, MAX_NAME_LEN)?,
            computer_id: ComputerId(fields.required(COMPUTER_ID, "the computer id")?.array()?),
            protocol_version,
            push_key: PushKey::from_field(fields.required(PUSH_KEY, "the push key")?)?,
        })
    }
}

fn within_limit(bytes: &[u8]) -> Result<(), FormatError> {
    if bytes.len() > MAX_PAIRING_PAYLOAD_LEN {
        return Err(FormatError::TooLong {
            what: "a pairing payload",
            limit: MAX_PAIRING_PAYLOAD_LEN,
            actual: bytes.len(),
        });
    }
    Ok(())
}

impl fmt::Debug for PhoneHello {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PhoneHello")
            .field("platform", &self.platform)
            .field("app_version", &self.app_version)
            .field("protocol_versions", &self.protocol_versions)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use proptest::prelude::*;

    use super::*;
    use crate::codec::IGNORABLE;

    fn hello() -> PhoneHello {
        PhoneHello {
            device_name: "Zoe 的 iPhone".to_owned(),
            platform: Platform::Ios,
            app_version: "1.4.0".to_owned(),
            protocol_versions: ProtocolVersions::new(&[1, 2]).unwrap(),
        }
    }

    fn grant() -> ComputerGrant {
        ComputerGrant {
            computer_name: "工作室的 Mac".to_owned(),
            computer_id: ComputerId::from_bytes([3; COMPUTER_ID_LEN]),
            protocol_version: 2,
            push_key: PushKey::from_bytes(&[9; 32]).unwrap(),
        }
    }

    #[test]
    fn a_hello_round_trips() {
        let encoded = hello().encode().unwrap();
        assert_eq!(PhoneHello::decode(&encoded).unwrap(), hello());
    }

    #[test]
    fn a_grant_round_trips_with_its_push_key() {
        let encoded = grant().encode().unwrap();
        let decoded = ComputerGrant::decode(&encoded).unwrap();
        assert_eq!(decoded.computer_name, "工作室的 Mac");
        assert_eq!(decoded.computer_id, grant().computer_id);
        assert_eq!(decoded.protocol_version, 2);
        assert_eq!(decoded.push_key.as_bytes(), &[9; 32]);
    }

    #[test]
    fn the_grant_never_prints_its_push_key() {
        let printed = format!("{:?}", grant());
        assert!(printed.contains("工作室的 Mac"));
        assert!(!printed.contains("9, 9"));
    }

    #[test]
    fn names_that_could_mislead_the_person_approving_are_refused() {
        for spoof in [
            "Mac\u{202E}enohPi",
            "Zoe 的 iPhone\nVerified",
            "Zoe\u{2028}iPhone",
        ] {
            let mut spoofed = hello();
            spoofed.device_name = spoof.to_owned();
            assert_eq!(
                spoofed.encode().err(),
                Some(FormatError::Text("the device name"))
            );
        }
        let mut spoofed = grant();
        spoofed.computer_name = "Studio\u{200B}".to_owned();
        assert_eq!(
            spoofed.encode().err(),
            Some(FormatError::Text("the computer name"))
        );
        let mut long = hello();
        long.device_name = "a".repeat(MAX_NAME_LEN + 1);
        assert!(matches!(long.encode(), Err(FormatError::TooLong { .. })));
    }

    #[test]
    fn a_newer_phone_may_add_fields_and_platforms_an_older_computer_skips() {
        let mut encoded = hello().encode().unwrap().to_vec();
        encoded[3 + "Zoe 的 iPhone".len() + 3] = 7;
        let mut writer = Writer::with_capacity(16);
        writer.field(IGNORABLE | 1, b"later").unwrap();
        encoded.extend_from_slice(&writer.into_bytes());
        let decoded = PhoneHello::decode(&encoded).unwrap();
        assert_eq!(decoded.platform, Platform::Other(7));
    }

    #[test]
    fn a_field_the_computer_must_understand_is_refused() {
        let mut encoded = grant().encode().unwrap().to_vec();
        let mut writer = Writer::with_capacity(16);
        writer.field(5, b"new").unwrap();
        encoded.extend_from_slice(&writer.into_bytes());
        assert_eq!(
            ComputerGrant::decode(&encoded).err(),
            Some(FormatError::UnknownField(5))
        );
    }

    #[test]
    fn a_malformed_grant_is_refused_without_repeating_its_key() {
        let mut writer = Writer::with_capacity(64);
        writer.field(COMPUTER_NAME, b"Studio").unwrap();
        writer.field(PUSH_KEY, &[0xab; 31]).unwrap();
        writer.field_u16(PROTOCOL_VERSION, 1).unwrap();
        writer.field(COMPUTER_ID, &[1; COMPUTER_ID_LEN]).unwrap();
        let error = ComputerGrant::decode(&writer.into_bytes()).unwrap_err();
        assert_eq!(
            error,
            FormatError::Length {
                what: "the push key",
                actual: 31
            }
        );
        for printed in [format!("{error}"), format!("{error:?}")] {
            assert!(!printed.contains("171") && !printed.to_lowercase().contains("ab, "));
        }
    }

    #[test]
    fn payloads_over_the_limit_are_refused_before_parsing() {
        let oversized = vec![0u8; MAX_PAIRING_PAYLOAD_LEN + 1];
        assert!(matches!(
            PhoneHello::decode(&oversized),
            Err(FormatError::TooLong { .. })
        ));
        assert!(matches!(
            ComputerGrant::decode(&oversized),
            Err(FormatError::TooLong { .. })
        ));
    }

    proptest! {
        #[test]
        fn decoding_arbitrary_bytes_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..1100)) {
            let _ = PhoneHello::decode(&bytes);
            let _ = ComputerGrant::decode(&bytes);
        }
    }
}
