//! The frame every push plaintext shares, whichever fields it holds:
//! `version: u8 | fields_len: u16 | fields | zeros`, padded to a multiple of [`PADDING_BLOCK`]
//! bytes and at most [`MAX_PADDED_LEN`], so the push services learn little from its length.

use zeroize::Zeroizing;

use crate::codec::{Reader, Writer, u16_len};
use crate::error::FormatError;

pub(super) const FORMAT_VERSION: u8 = 1;
pub(super) const PREFIX_LEN: usize = 3;
pub(super) const PADDING_BLOCK: usize = 256;
// Leaves room for fields a newer computer adds.
pub(super) const MAX_PADDED_LEN: usize = 2048;

pub(super) fn pad(fields: &[u8]) -> Result<Zeroizing<Vec<u8>>, FormatError> {
    let padded_len = (PREFIX_LEN + fields.len()).next_multiple_of(PADDING_BLOCK);
    if padded_len > MAX_PADDED_LEN {
        return Err(FormatError::TooLong {
            what: "a notification",
            limit: MAX_PADDED_LEN,
            actual: padded_len,
        });
    }
    let mut writer = Writer::with_capacity(padded_len);
    writer.u8(FORMAT_VERSION);
    writer.u16(u16_len(fields.len(), "the fields")?);
    writer.bytes(fields);
    writer.zeros(padded_len - writer.len());
    Ok(writer.into_bytes())
}

/// The fields inside a padded plaintext, once its size, version and padding check out.
pub(super) fn unpad(plaintext: &[u8]) -> Result<&[u8], FormatError> {
    if plaintext.len() > MAX_PADDED_LEN {
        return Err(FormatError::TooLong {
            what: "a notification",
            limit: MAX_PADDED_LEN,
            actual: plaintext.len(),
        });
    }
    if !plaintext.len().is_multiple_of(PADDING_BLOCK) {
        return Err(FormatError::Length {
            what: "a notification",
            actual: plaintext.len(),
        });
    }
    let mut reader = Reader::new(plaintext);
    let version = reader.u8()?;
    if version != FORMAT_VERSION {
        return Err(FormatError::UnsupportedVersion(version));
    }
    let fields_len = usize::from(reader.u16()?);
    let fields = reader.take(fields_len)?;
    if reader.rest().iter().any(|byte| *byte != 0) {
        return Err(FormatError::Value("the padding"));
    }
    Ok(fields)
}
