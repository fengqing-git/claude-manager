use std::fmt;

use crate::error::FormatError;

const LEN: usize = 16;
const TEXT_LEN: usize = 36;
const HYPHENS: [usize; 4] = [8, 13, 18, 23];

/// A device's id at the relay server: the UUID it signed in with, which relay frames carry to
/// address it. It is not secret.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct DeviceId([u8; LEN]);

impl DeviceId {
    pub const fn from_bytes(bytes: [u8; LEN]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; LEN] {
        &self.0
    }

    /// Reads the hyphenated form the server's JSON uses, in either case.
    pub fn parse(text: &str) -> Result<Self, FormatError> {
        const WHAT: &str = "a device id";
        if text.len() != TEXT_LEN {
            return Err(FormatError::Length {
                what: WHAT,
                actual: text.len(),
            });
        }
        let mut bytes = [0u8; LEN];
        let mut digits = 0;
        for (index, character) in text.bytes().enumerate() {
            if HYPHENS.contains(&index) {
                if character != b'-' {
                    return Err(FormatError::Text(WHAT));
                }
                continue;
            }
            let value = hex_value(character).ok_or(FormatError::Text(WHAT))?;
            let shift = if digits % 2 == 0 { 4 } else { 0 };
            bytes[digits / 2] |= value << shift;
            digits += 1;
        }
        Ok(Self(bytes))
    }
}

/// The server's form: lowercase and hyphenated.
impl fmt::Display for DeviceId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, byte) in self.0.iter().enumerate() {
            if matches!(index, 4 | 6 | 8 | 10) {
                formatter.write_str("-")?;
            }
            write!(formatter, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for DeviceId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "DeviceId({self})")
    }
}

fn hex_value(character: u8) -> Option<u8> {
    match character {
        b'0'..=b'9' => Some(character - b'0'),
        b'a'..=b'f' => Some(character - b'a' + 10),
        b'A'..=b'F' => Some(character - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const TEXT: &str = "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0";

    #[test]
    fn reads_and_writes_the_servers_form() {
        let id = DeviceId::parse(TEXT).unwrap();
        assert_eq!(id.as_bytes()[..3], [0x0f, 0x1e, 0x2d]);
        assert_eq!(id.to_string(), TEXT);
        assert_eq!(DeviceId::parse(&TEXT.to_uppercase()).unwrap(), id);
        assert_eq!(format!("{id:?}"), format!("DeviceId({TEXT})"));
    }

    #[test]
    fn refuses_anything_but_a_hyphenated_uuid() {
        for bad in [
            "0f1e2d3c4b5a69788796a5b4c3d2e1f0",
            "{0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0}",
            "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f",
        ] {
            assert!(matches!(
                DeviceId::parse(bad),
                Err(FormatError::Length { .. })
            ));
        }
        for bad in [
            "0f1e2d3c-4b5a-6978-8796_a5b4c3d2e1f0",
            "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1fg",
            "0f1e2d3c--b5a-6978-8796-a5b4c3d2e1f0",
            "+f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0",
        ] {
            assert_eq!(DeviceId::parse(bad), Err(FormatError::Text("a device id")));
        }
    }

    proptest! {
        #[test]
        fn every_id_round_trips(bytes in any::<[u8; LEN]>()) {
            let id = DeviceId::from_bytes(bytes);
            prop_assert_eq!(DeviceId::parse(&id.to_string()).unwrap(), id);
        }

        #[test]
        fn parsing_arbitrary_text_never_panics(text in ".{0,40}") {
            let _ = DeviceId::parse(&text);
        }
    }
}
