//! What the relay server and the push services see beside the sealed text: the collapse id,
//! `<computer id>.<tag>`. It names the computer, so that a phone paired with several picks the
//! key to open the push with before reading anything; the tag, one per conversation or account,
//! is the computer's choice and should tell nobody else which conversation it is.

use super::limits::MAX_COLLAPSE_TAG_LEN;
use super::notification::MAX_COLLAPSE_ID_LEN;
use crate::error::FormatError;
use crate::pairing::{COMPUTER_ID_TEXT_LEN, ComputerId};
use crate::text::{Text, check_text};

const SEPARATOR: u8 = b'.';

/// The collapse id for `computer`'s notifications that `tag` names: the computer's id as
/// [`ComputerId`]'s `Display` writes it, a dot, then `tag`, 1 to [`MAX_COLLAPSE_TAG_LEN`] of
/// `[A-Za-z0-9._-]`. Pass it to the server and keep it in the sealed message alike.
pub fn push_collapse_id(computer: &ComputerId, tag: &str) -> Result<String, FormatError> {
    check_text(
        tag,
        Text::Identifier,
        MAX_COLLAPSE_TAG_LEN,
        "the collapse tag",
    )?;
    Ok(format!("{computer}.{tag}"))
}

/// The computer a collapse id names, read before the push is opened. The opened message's own
/// computer must then be the same.
pub fn computer_of_collapse_id(collapse_id: &str) -> Result<ComputerId, FormatError> {
    const WHAT: &str = "the collapse id";
    check_text(collapse_id, Text::Identifier, MAX_COLLAPSE_ID_LEN, WHAT)?;
    // Identifiers are ASCII, so every index below falls on a character boundary.
    let bytes = collapse_id.as_bytes();
    if bytes.len() <= COMPUTER_ID_TEXT_LEN + 1 || bytes[COMPUTER_ID_TEXT_LEN] != SEPARATOR {
        return Err(FormatError::Value(WHAT));
    }
    ComputerId::parse(&collapse_id[..COMPUTER_ID_TEXT_LEN]).map_err(|_| FormatError::Value(WHAT))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const ID: ComputerId = ComputerId::from_bytes([
        0x0f, 0x1e, 0x2d, 0x3c, 0x4b, 0x5a, 0x69, 0x78, 0x87, 0x96, 0xa5, 0xb4, 0xc3, 0xd2, 0xe1,
        0xf0,
    ]);
    const TEXT: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f0";

    #[test]
    fn a_computer_id_has_one_written_form() {
        assert_eq!(ID.to_string(), TEXT);
        assert_eq!(ComputerId::parse(TEXT).unwrap(), ID);
        assert_eq!(
            ComputerId::parse(&TEXT.to_uppercase()),
            Err(FormatError::Text("a computer id"))
        );
        for bad in ["0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0", "0f1e", ""] {
            assert!(matches!(
                ComputerId::parse(bad),
                Err(FormatError::Length { .. })
            ));
        }
        for bad in [
            "0f1e2d3c4b5a69788796a5b4c3d2e1fg",
            "+f1e2d3c4b5a69788796a5b4c3d2e1f0",
            " f1e2d3c4b5a69788796a5b4c3d2e1f0",
        ] {
            assert_eq!(
                ComputerId::parse(bad),
                Err(FormatError::Text("a computer id"))
            );
        }
        // Thirty-two bytes, but not thirty-two characters of hex.
        assert!(ComputerId::parse("界界界界界界界界界界ab").is_err());
    }

    #[test]
    fn a_collapse_id_starts_with_the_computer() {
        let collapse_id = push_collapse_id(&ID, "Qm9vazEyMzQ1Njc4OTAx").unwrap();
        assert_eq!(collapse_id, format!("{TEXT}.Qm9vazEyMzQ1Njc4OTAx"));
        assert_eq!(computer_of_collapse_id(&collapse_id).unwrap(), ID);

        let longest = push_collapse_id(&ID, &"t".repeat(MAX_COLLAPSE_TAG_LEN)).unwrap();
        assert_eq!(longest.len(), MAX_COLLAPSE_ID_LEN);
        assert_eq!(computer_of_collapse_id(&longest).unwrap(), ID);
        assert!(push_collapse_id(&ID, &"t".repeat(MAX_COLLAPSE_TAG_LEN + 1)).is_err());
        for bad in ["", "a b", "a/b", "ü"] {
            assert!(push_collapse_id(&ID, bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn collapse_ids_without_a_computer_are_refused() {
        for bad in [
            "conversation-3".to_owned(),
            TEXT.to_owned(),
            format!("{TEXT}."),
            format!("{TEXT}-tag"),
            format!("{}.tag", TEXT.to_uppercase()),
            "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0.tag".to_owned(),
            format!("{TEXT}.{}", "t".repeat(MAX_COLLAPSE_TAG_LEN + 1)),
            format!("{TEXT}.a b"),
        ] {
            assert!(computer_of_collapse_id(&bad).is_err(), "{bad:?}");
        }
    }

    proptest! {
        #[test]
        fn every_computer_round_trips(bytes in any::<[u8; 16]>(), tag in "[A-Za-z0-9._-]{1,31}") {
            let computer = ComputerId::from_bytes(bytes);
            prop_assert_eq!(ComputerId::parse(&computer.to_string()).unwrap(), computer);
            let collapse_id = push_collapse_id(&computer, &tag).unwrap();
            prop_assert_eq!(computer_of_collapse_id(&collapse_id).unwrap(), computer);
        }

        #[test]
        fn reading_arbitrary_text_never_panics(text in "\\PC{0,70}") {
            let _ = ComputerId::parse(&text);
            let _ = computer_of_collapse_id(&text);
        }
    }
}
