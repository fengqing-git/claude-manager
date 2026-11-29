use std::io;
use std::path::Path;

use crate::manifest::Role;
use crate::verified_member;

use super::InstalledRelease;
use super::files::{open, trusted_acl};

impl InstalledRelease {
    /// Reads only the bytes verified against this release's signed inventory.
    pub fn read_verified_member(
        &self,
        path: &Path,
        role: Role,
        limit: usize,
    ) -> io::Result<Vec<u8>> {
        let member = verified_member::select(&self.manifest, path, role, limit)?;
        let mut directory = self.root.clone();
        let mut held = Vec::new();
        if let Some(parent) = path.parent() {
            for part in parent.components() {
                directory.push(part);
                let handle = open(&directory, true)?;
                trusted_acl(&handle)?;
                held.push(handle);
            }
        }
        let mut file = open(&self.root.join(path), false)?;
        trusted_acl(&file)?;
        if file.metadata()?.len() != member.size {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "installed file size differs from the signed member",
            ));
        }
        let bytes = verified_member::read(&mut file, member, limit)?;
        drop(held);
        Ok(bytes)
    }
}
