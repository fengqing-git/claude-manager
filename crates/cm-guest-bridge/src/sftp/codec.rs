use std::io;
pub(super) const LIMIT: usize = 128 * 1024;
pub(super) struct Read<'a> {
    bytes: &'a [u8],
}
impl<'a> Read<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }
    pub fn u32(&mut self) -> io::Result<u32> {
        Ok(u32::from_be_bytes(
            self.take(4)?.try_into().map_err(|_| bad())?,
        ))
    }
    pub fn u64(&mut self) -> io::Result<u64> {
        Ok(u64::from_be_bytes(
            self.take(8)?.try_into().map_err(|_| bad())?,
        ))
    }
    pub fn string(&mut self) -> io::Result<&'a [u8]> {
        let size = self.u32()? as usize;
        if size > LIMIT {
            return Err(bad());
        }
        self.take(size)
    }
    pub fn text(&mut self) -> io::Result<&'a str> {
        std::str::from_utf8(self.string()?).map_err(|_| bad())
    }
    pub fn done(&self) -> io::Result<()> {
        if self.bytes.is_empty() {
            Ok(())
        } else {
            Err(bad())
        }
    }
    fn take(&mut self, size: usize) -> io::Result<&'a [u8]> {
        if self.bytes.len() < size {
            return Err(bad());
        }
        let (value, rest) = self.bytes.split_at(size);
        self.bytes = rest;
        Ok(value)
    }
}
pub(super) fn string(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    out.extend_from_slice(bytes);
}
pub(super) fn bad() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid SFTP request")
}
#[derive(Default, Clone, Debug)]
pub(super) struct Attrs {
    pub size: Option<u64>,
    pub owner: Option<(u32, u32)>,
    pub permissions: Option<u32>,
    pub times: Option<(u32, u32)>,
}
impl Attrs {
    pub fn read(input: &mut Read<'_>) -> io::Result<Self> {
        let flags = input.u32()?;
        if flags & !0x8000000f != 0 {
            return Err(bad());
        }
        let size = if flags & 1 != 0 {
            Some(input.u64()?)
        } else {
            None
        };
        let owner = if flags & 2 != 0 {
            Some((input.u32()?, input.u32()?))
        } else {
            None
        };
        let permissions = if flags & 4 != 0 {
            Some(input.u32()?)
        } else {
            None
        };
        let times = if flags & 8 != 0 {
            Some((input.u32()?, input.u32()?))
        } else {
            None
        };
        if flags & 0x80000000 != 0 {
            let count = input.u32()?;
            if count > 16 {
                return Err(bad());
            }
            for _ in 0..count {
                input.string()?;
                input.string()?;
            }
        }
        Ok(Self {
            size,
            owner,
            permissions,
            times,
        })
    }
    pub fn write(&self, out: &mut Vec<u8>) {
        let flags = u32::from(self.size.is_some())
            | (u32::from(self.owner.is_some()) * 2)
            | (u32::from(self.permissions.is_some()) * 4)
            | (u32::from(self.times.is_some()) * 8);
        out.extend_from_slice(&flags.to_be_bytes());
        if let Some(size) = self.size {
            out.extend_from_slice(&size.to_be_bytes());
        }
        if let Some((uid, gid)) = self.owner {
            out.extend_from_slice(&uid.to_be_bytes());
            out.extend_from_slice(&gid.to_be_bytes());
        }
        if let Some(mode) = self.permissions {
            out.extend_from_slice(&mode.to_be_bytes());
        }
        if let Some((a, m)) = self.times {
            out.extend_from_slice(&a.to_be_bytes());
            out.extend_from_slice(&m.to_be_bytes());
        }
    }
}
