//! The compact binary encoding behind every header in this crate.
//!
//! Integers are big-endian. A header is a run of fields, `number: u8 | length: u16 | value`, in
//! strictly ascending order of number. A reader skips an unknown field whose number has the high
//! bit set and refuses any other unknown field: the newer peer, which knows what its addition
//! means, decides whether an older one may ignore it.

use std::fmt;

use zeroize::Zeroizing;

use crate::error::FormatError;
use crate::text::{Text, check_text};

/// Field numbers and message kinds from here up may be skipped by a peer that does not know them.
pub(crate) const IGNORABLE: u8 = 0x80;
pub(crate) const FIELD_OVERHEAD: usize = 3;

pub(crate) struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    pub(crate) fn take(&mut self, len: usize) -> Result<&'a [u8], FormatError> {
        if len > self.bytes.len() {
            return Err(FormatError::Truncated {
                missing: len - self.bytes.len(),
            });
        }
        let (taken, rest) = self.bytes.split_at(len);
        self.bytes = rest;
        Ok(taken)
    }

    pub(crate) fn array<const N: usize>(&mut self) -> Result<[u8; N], FormatError> {
        let mut array = [0u8; N];
        array.copy_from_slice(self.take(N)?);
        Ok(array)
    }

    pub(crate) fn u8(&mut self) -> Result<u8, FormatError> {
        self.array::<1>().map(|[byte]| byte)
    }

    pub(crate) fn u16(&mut self) -> Result<u16, FormatError> {
        self.array().map(u16::from_be_bytes)
    }

    pub(crate) fn u32(&mut self) -> Result<u32, FormatError> {
        self.array().map(u32::from_be_bytes)
    }

    pub(crate) fn remaining(&self) -> usize {
        self.bytes.len()
    }

    pub(crate) fn rest(self) -> &'a [u8] {
        self.bytes
    }

    pub(crate) fn finish(self) -> Result<(), FormatError> {
        no_more(self.bytes)
    }
}

pub(crate) fn no_more(bytes: &[u8]) -> Result<(), FormatError> {
    match bytes.len() {
        0 => Ok(()),
        count => Err(FormatError::TrailingBytes { count }),
    }
}

/// Builds bytes in a buffer that is wiped when dropped. Callers size it up front so that a key
/// written into it is never left behind in a buffer that had to grow.
pub(crate) struct Writer {
    bytes: Zeroizing<Vec<u8>>,
}

impl Writer {
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        Self {
            bytes: Zeroizing::new(Vec::with_capacity(capacity)),
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.bytes.len()
    }

    pub(crate) fn u8(&mut self, value: u8) {
        self.bytes.push(value);
    }

    pub(crate) fn u16(&mut self, value: u16) {
        self.bytes.extend_from_slice(&value.to_be_bytes());
    }

    pub(crate) fn u32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_be_bytes());
    }

    pub(crate) fn bytes(&mut self, value: &[u8]) {
        self.bytes.extend_from_slice(value);
    }

    pub(crate) fn zeros(&mut self, count: usize) {
        let len = self.bytes.len() + count;
        self.bytes.resize(len, 0);
    }

    pub(crate) fn field(&mut self, number: u8, value: &[u8]) -> Result<(), FormatError> {
        let len = u16_len(value.len(), "a field")?;
        self.u8(number);
        self.u16(len);
        self.bytes(value);
        Ok(())
    }

    pub(crate) fn field_u8(&mut self, number: u8, value: u8) -> Result<(), FormatError> {
        self.field(number, &[value])
    }

    pub(crate) fn field_u16(&mut self, number: u8, value: u16) -> Result<(), FormatError> {
        self.field(number, &value.to_be_bytes())
    }

    pub(crate) fn field_u64(&mut self, number: u8, value: u64) -> Result<(), FormatError> {
        self.field(number, &value.to_be_bytes())
    }

    pub(crate) fn into_bytes(self) -> Zeroizing<Vec<u8>> {
        self.bytes
    }
}

pub(crate) fn u16_len(len: usize, what: &'static str) -> Result<u16, FormatError> {
    if len > usize::from(u16::MAX) {
        return Err(FormatError::TooLong {
            what,
            limit: usize::from(u16::MAX),
            actual: len,
        });
    }
    // Lossless: checked against u16::MAX above.
    Ok(len as u16)
}

/// The known fields of one header, read and checked in a single pass.
pub(crate) struct Fields<'a> {
    known: Vec<(u8, &'a [u8])>,
}

impl<'a> Fields<'a> {
    /// `known` lists the field numbers this version understands.
    pub(crate) fn parse(bytes: &'a [u8], known: &[u8]) -> Result<Self, FormatError> {
        let mut reader = Reader::new(bytes);
        let mut fields = Vec::new();
        let mut previous = None;
        while reader.remaining() > 0 {
            let number = reader.u8()?;
            let len = usize::from(reader.u16()?);
            let value = reader.take(len)?;
            if previous.is_some_and(|previous| number <= previous) {
                return Err(FormatError::FieldOrder(number));
            }
            previous = Some(number);
            if known.contains(&number) {
                fields.push((number, value));
            } else if number < IGNORABLE {
                return Err(FormatError::UnknownField(number));
            }
        }
        Ok(Self { known: fields })
    }

    pub(crate) fn optional(&self, number: u8, name: &'static str) -> Option<Field<'a>> {
        self.known
            .iter()
            .find(|(known, _)| *known == number)
            .map(|&(_, value)| Field { name, value })
    }

    pub(crate) fn required(
        &self,
        number: u8,
        name: &'static str,
    ) -> Result<Field<'a>, FormatError> {
        self.optional(number, name)
            .ok_or(FormatError::Missing(name))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Field<'a> {
    name: &'static str,
    value: &'a [u8],
}

impl<'a> Field<'a> {
    pub(crate) fn bytes(self) -> &'a [u8] {
        self.value
    }

    pub(crate) fn exact(self, len: usize) -> Result<&'a [u8], FormatError> {
        if self.value.len() != len {
            return Err(FormatError::Length {
                what: self.name,
                actual: self.value.len(),
            });
        }
        Ok(self.value)
    }

    pub(crate) fn array<const N: usize>(self) -> Result<[u8; N], FormatError> {
        let mut array = [0u8; N];
        array.copy_from_slice(self.exact(N)?);
        Ok(array)
    }

    pub(crate) fn u8(self) -> Result<u8, FormatError> {
        self.array::<1>().map(|[byte]| byte)
    }

    pub(crate) fn u16(self) -> Result<u16, FormatError> {
        self.array().map(u16::from_be_bytes)
    }

    pub(crate) fn u64(self) -> Result<u64, FormatError> {
        self.array().map(u64::from_be_bytes)
    }

    pub(crate) fn text(self, kind: Text, limit: usize) -> Result<String, FormatError> {
        let text = std::str::from_utf8(self.value).map_err(|source| FormatError::Utf8 {
            what: self.name,
            source,
        })?;
        check_text(text, kind, limit, self.name)?;
        Ok(text.to_owned())
    }
}

pub(crate) fn write_hex(formatter: &mut fmt::Formatter<'_>, bytes: &[u8]) -> fmt::Result {
    bytes
        .iter()
        .try_for_each(|byte| write!(formatter, "{byte:02x}"))
}

#[cfg(test)]
#[path = "codec_tests.rs"]
mod tests;
