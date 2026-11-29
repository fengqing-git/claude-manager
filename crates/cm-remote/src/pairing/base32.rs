//! RFC 4648 base32 without padding: every character is one a QR code's alphanumeric mode holds,
//! and decoding ignores case.

use zeroize::Zeroizing;

const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

pub(crate) const fn encoded_len(len: usize) -> usize {
    (len * 8).div_ceil(5)
}

/// Appends the encoding of `bytes`. Give `text` the room for it beforehand, so that a secret
/// written into it is never left behind in a buffer that had to grow.
pub(crate) fn encode_into(bytes: &[u8], text: &mut String) {
    let mut buffer: u16 = 0;
    let mut bits: u32 = 0;
    for byte in bytes {
        buffer = (buffer << 8) | u16::from(*byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            text.push(symbol(buffer >> bits));
            buffer &= (1 << bits) - 1;
        }
    }
    if bits > 0 {
        text.push(symbol(buffer << (5 - bits)));
    }
}

/// The bytes `text` encodes. Only the canonical encoding is accepted, in either case: no
/// padding, no other characters, and no bits left over.
pub(crate) fn decode(text: &str) -> Option<Zeroizing<Vec<u8>>> {
    if matches!(text.len() % 8, 1 | 3 | 6) {
        return None;
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(text.len() * 5 / 8));
    let mut buffer: u16 = 0;
    let mut bits: u32 = 0;
    for character in text.bytes() {
        buffer = (buffer << 5) | u16::from(value(character)?);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            bytes.push(((buffer >> bits) & 0xff) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    (buffer == 0).then_some(bytes)
}

fn symbol(index: u16) -> char {
    char::from(ALPHABET[usize::from(index & 31)])
}

fn value(character: u8) -> Option<u8> {
    match character {
        b'A'..=b'Z' => Some(character - b'A'),
        b'a'..=b'z' => Some(character - b'a'),
        b'2'..=b'7' => Some(character - b'2' + 26),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn encode(bytes: &[u8]) -> String {
        let mut text = String::with_capacity(encoded_len(bytes.len()));
        encode_into(bytes, &mut text);
        text
    }

    #[test]
    fn matches_the_rfc_4648_test_vectors() {
        for (bytes, text) in [
            ("", ""),
            ("f", "MY"),
            ("fo", "MZXQ"),
            ("foo", "MZXW6"),
            ("foob", "MZXW6YQ"),
            ("fooba", "MZXW6YTB"),
            ("foobar", "MZXW6YTBOI"),
        ] {
            assert_eq!(encode(bytes.as_bytes()), text);
            assert_eq!(decode(text).unwrap().as_slice(), bytes.as_bytes());
            assert_eq!(
                decode(&text.to_lowercase()).unwrap().as_slice(),
                bytes.as_bytes()
            );
        }
    }

    #[test]
    fn refuses_padding_strangers_and_leftover_bits() {
        for bad in [
            "MY======", "MZXW6YQ=", "MZ XQ", "MZXW1", "M", "MZX", "MZXW6Y", "MZ",
        ] {
            assert!(decode(bad).is_none(), "{bad}");
        }
    }

    proptest! {
        #[test]
        fn decoding_reverses_encoding(bytes in proptest::collection::vec(any::<u8>(), 0..300)) {
            let text = encode(&bytes);
            prop_assert_eq!(text.len(), encoded_len(bytes.len()));
            let decoded = decode(&text).unwrap();
            prop_assert_eq!(decoded.as_slice(), &bytes[..]);
        }

        #[test]
        fn decoding_arbitrary_text_never_panics(text in ".{0,64}") {
            if let Some(bytes) = decode(&text) {
                prop_assert_eq!(encode(&bytes), text.to_uppercase());
            }
        }
    }
}
