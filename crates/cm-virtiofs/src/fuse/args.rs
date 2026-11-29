//! Reading a request's arguments. Everything is bounds-checked: running out of bytes is the guest's
//! error, never a panic.

use nix::errno::Errno;

pub(super) struct Args<'a>(&'a [u8]);

impl<'a> Args<'a> {
    pub(super) fn new(bytes: &'a [u8]) -> Self {
        Self(bytes)
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8], Errno> {
        if self.0.len() < count {
            return Err(Errno::EINVAL);
        }
        let (taken, rest) = self.0.split_at(count);
        self.0 = rest;
        Ok(taken)
    }

    pub(super) fn u32(&mut self) -> Result<u32, Errno> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    pub(super) fn u64(&mut self) -> Result<u64, Errno> {
        let low = u64::from(self.u32()?);
        let high = u64::from(self.u32()?);
        Ok(low | (high << 32))
    }

    pub(super) fn skip(&mut self, count: usize) -> Result<(), Errno> {
        self.take(count).map(drop)
    }

    /// Up to the next NUL, which must exist. The name is checked later, by what it is used for.
    pub(super) fn string(&mut self) -> Result<&'a [u8], Errno> {
        let end = self
            .0
            .iter()
            .position(|byte| *byte == 0)
            .ok_or(Errno::EINVAL)?;
        let string = self.take(end)?;
        self.skip(1)?;
        Ok(string)
    }

    /// The final string of a request: nothing may come after it.
    pub(super) fn last_string(&mut self) -> Result<&'a [u8], Errno> {
        let string = self.string()?;
        self.finish()?;
        Ok(string)
    }

    pub(super) fn bytes(&mut self, count: usize) -> Result<&'a [u8], Errno> {
        self.take(count)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn remaining(&self) -> usize {
        self.0.len()
    }

    pub(super) fn finish(&self) -> Result<(), Errno> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(Errno::EINVAL)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_little_endian_integers() {
        let mut args = Args::new(&[1, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 1]);
        assert_eq!(args.u32(), Ok(1));
        assert_eq!(args.u64(), Ok(0x0100_0000_0000_0002));
        assert!(args.is_empty());
    }

    #[test]
    fn running_out_of_bytes_is_an_error() {
        assert_eq!(Args::new(&[1, 2, 3]).u32(), Err(Errno::EINVAL));
        assert_eq!(Args::new(&[1, 2, 3, 4, 5, 6, 7]).u64(), Err(Errno::EINVAL));
    }

    #[test]
    fn a_string_needs_its_terminator() {
        assert_eq!(Args::new(b"name").string(), Err(Errno::EINVAL));
        assert_eq!(Args::new(b"name\0").last_string(), Ok(&b"name"[..]));
    }

    #[test]
    fn nothing_may_follow_the_last_string() {
        assert_eq!(Args::new(b"name\0more\0").last_string(), Err(Errno::EINVAL));
        let mut args = Args::new(b"old\0new\0");
        assert_eq!(args.string(), Ok(&b"old"[..]));
        assert_eq!(args.last_string(), Ok(&b"new"[..]));
    }
}
