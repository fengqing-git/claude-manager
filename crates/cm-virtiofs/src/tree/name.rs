//! A single directory-entry name that is safe to hand to `*at` calls.

use std::ffi::CString;

use nix::errno::Errno;

/// The kernel's FUSE limit. APFS counts 255 characters, so a name in Chinese can exceed 255
/// bytes and must stay reachable; the volume itself rejects anything too long.
const MAX_NAME_BYTES: usize = 1024;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Name<'a>(&'a [u8]);

impl<'a> Name<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Result<Self, Errno> {
        if bytes.is_empty() || bytes == b"." || bytes == b".." {
            return Err(Errno::EINVAL);
        }
        if bytes.len() > MAX_NAME_BYTES {
            return Err(Errno::ENAMETOOLONG);
        }
        if bytes.iter().any(|byte| matches!(byte, b'/' | 0)) {
            return Err(Errno::EINVAL);
        }
        Ok(Self(bytes))
    }

    pub(crate) fn as_bytes(self) -> &'a [u8] {
        self.0
    }

    pub(super) fn to_c_string(self) -> Result<CString, Errno> {
        // `new` already refused NUL, so this only fails if that invariant is broken.
        CString::new(self.0).map_err(|_| Errno::EINVAL)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_ordinary_names_up_to_the_limit() {
        assert!(Name::new(b"a").is_ok());
        assert!(Name::new(b"...").is_ok());
        assert!(Name::new("資料夾".as_bytes()).is_ok());
        assert!(Name::new(&[b'x'; 255]).is_ok());
    }

    #[test]
    fn rejects_names_that_could_leave_the_directory() {
        for bad in [&b""[..], b".", b"..", b"a/b", b"/", b"../x", b"a\0b"] {
            assert_eq!(
                Name::new(bad).map(|_| ()).err(),
                Some(Errno::EINVAL),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn rejects_names_over_the_kernel_limit() {
        assert_eq!(
            Name::new(&[b'x'; 1025]).map(|_| ()).err(),
            Some(Errno::ENAMETOOLONG)
        );
    }
}
