//! Extended attributes. The guest sees only the `user.` namespace, which maps to the same names
//! without the prefix on the Mac. `com.apple.*` is not reachable at all, so the guest can neither
//! see nor remove things like the quarantine flag.

use std::ffi::CString;
use std::os::fd::{AsFd, OwnedFd};
use std::sync::Arc;

use nix::errno::Errno;

use super::attr::Kind;
use super::{FsResult, NodeId, ROOT_NODE, SharedTree, sys};

const GUEST_PREFIX: &[u8] = b"user.";
const HIDDEN_PREFIX: &[u8] = b"com.apple.";
/// Linux's XATTR_SIZE_MAX and XATTR_LIST_MAX.
const MAX_VALUE_BYTES: usize = 64 << 10;
const MAX_LIST_BYTES: usize = 64 << 10;
/// The most of a host name list read at once. Longer than the guest's limit, because hidden
/// names are filtered out afterwards.
const MAX_HOST_LIST_BYTES: usize = 1 << 20;
/// macOS's XATTR_MAXNAMELEN.
const MAX_HOST_NAME_BYTES: usize = 127;

fn is_hidden(host_name: &[u8]) -> bool {
    host_name.len() >= HIDDEN_PREFIX.len()
        && host_name[..HIDDEN_PREFIX.len()].eq_ignore_ascii_case(HIDDEN_PREFIX)
}

/// `None` for names the guest has no access to. The caller decides what that means.
fn host_name(guest_name: &[u8]) -> FsResult<Option<CString>> {
    let Some(name) = guest_name.strip_prefix(GUEST_PREFIX) else {
        return Ok(None);
    };
    if name.is_empty() || is_hidden(name) {
        return Ok(None);
    }
    if name.len() > MAX_HOST_NAME_BYTES {
        return Err(Errno::ENAMETOOLONG);
    }
    CString::new(name).map(Some).map_err(|_| Errno::EINVAL)
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct XattrWrite<'a> {
    pub(crate) name: &'a [u8],
    pub(crate) value: &'a [u8],
    /// Host XATTR_CREATE / XATTR_REPLACE.
    pub(crate) flags: i32,
}

impl SharedTree {
    /// `capacity` must be above 0. A value that does not fit is ERANGE, as on Linux.
    pub(crate) fn get_xattr(
        &self,
        node: NodeId,
        name: &[u8],
        capacity: usize,
    ) -> FsResult<Vec<u8>> {
        if node == ROOT_NODE {
            return Err(Errno::ENOATTR);
        }
        let host = host_name(name)?.ok_or(Errno::ENOATTR)?;
        let fd = self.xattr_fd(node)?;
        let mut value = vec![0; capacity.min(MAX_VALUE_BYTES)];
        let read = sys::get_xattr(fd.as_fd(), &host, Some(&mut value))?;
        value.truncate(read);
        Ok(value)
    }

    pub(crate) fn xattr_size(&self, node: NodeId, name: &[u8]) -> FsResult<usize> {
        if node == ROOT_NODE {
            return Err(Errno::ENOATTR);
        }
        let host = host_name(name)?.ok_or(Errno::ENOATTR)?;
        let fd = self.xattr_fd(node)?;
        sys::get_xattr(fd.as_fd(), &host, None)
    }

    pub(crate) fn set_xattr(&self, node: NodeId, write: XattrWrite<'_>) -> FsResult<()> {
        self.require_writable_node(node)?;
        if write.value.len() > MAX_VALUE_BYTES {
            return Err(Errno::E2BIG);
        }
        let host = host_name(write.name)?.ok_or(Errno::ENOTSUP)?;
        let fd = self.xattr_fd(node)?;
        sys::set_xattr(fd.as_fd(), &host, write.value, write.flags)
    }

    pub(crate) fn remove_xattr(&self, node: NodeId, name: &[u8]) -> FsResult<()> {
        self.require_writable_node(node)?;
        let host = host_name(name)?.ok_or(Errno::ENOATTR)?;
        let fd = self.xattr_fd(node)?;
        sys::remove_xattr(fd.as_fd(), &host)
    }

    /// NUL-terminated guest names, without the ones the guest may not see.
    pub(crate) fn list_xattr(&self, node: NodeId) -> FsResult<Vec<u8>> {
        if node == ROOT_NODE {
            return Ok(Vec::new());
        }
        if self.with_state(|state| state.node_info(node))?.kind == Kind::Special {
            return Ok(Vec::new());
        }
        let fd = self.xattr_fd(node)?;
        let size = sys::list_xattr(fd.as_fd(), None)?;
        if size > MAX_HOST_LIST_BYTES {
            return Err(Errno::E2BIG);
        }
        let mut host_names = vec![0; size];
        if size > 0 {
            let read = sys::list_xattr(fd.as_fd(), Some(&mut host_names))?;
            host_names.truncate(read);
        }
        let mut names = Vec::new();
        for name in host_names.split(|byte| *byte == 0) {
            if name.is_empty() || is_hidden(name) {
                continue;
            }
            names.extend_from_slice(GUEST_PREFIX);
            names.extend_from_slice(name);
            names.push(0);
        }
        if names.len() > MAX_LIST_BYTES {
            return Err(Errno::E2BIG);
        }
        Ok(names)
    }

    fn require_writable_node(&self, node: NodeId) -> FsResult<()> {
        if node == ROOT_NODE {
            return Err(Errno::EROFS);
        }
        if self
            .with_state(|state| state.node_info(node))?
            .share
            .read_only
        {
            return Err(Errno::EROFS);
        }
        Ok(())
    }

    fn xattr_fd(&self, node: NodeId) -> FsResult<Arc<OwnedFd>> {
        if self.with_state(|state| state.node_info(node))?.kind == Kind::Special {
            return Err(Errno::ENOTSUP);
        }
        self.node_fd(node)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_only_the_user_namespace() {
        assert_eq!(
            host_name(b"user.foo").ok().flatten().as_deref(),
            Some(c"foo")
        );
        for name in [
            &b"security.capability"[..],
            b"system.posix_acl_access",
            b"trusted.x",
            b"foo",
        ] {
            assert_eq!(host_name(name).ok().flatten(), None, "{name:?}");
        }
    }

    #[test]
    fn apple_attributes_are_out_of_reach_in_any_case() {
        for name in [
            &b"user.com.apple.quarantine"[..],
            b"user.COM.Apple.provenance",
            b"user.",
        ] {
            assert_eq!(host_name(name).ok().flatten(), None, "{name:?}");
        }
    }

    #[test]
    fn rejects_names_macos_cannot_store() {
        let mut long = b"user.".to_vec();
        long.extend_from_slice(&[b'x'; 128]);
        assert_eq!(host_name(&long).err(), Some(Errno::ENAMETOOLONG));
    }
}
