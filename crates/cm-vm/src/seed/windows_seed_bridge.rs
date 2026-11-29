//! Refreshes only the authenticated bridge and checksum inventory in an existing seed.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};

use fatfs::{FatType, FileSystem, FsOptions};
use sha2::{Digest, Sha256};

use super::{VmError, invalid};
use crate::seed::GuestBridge;

const HELPER_LIMIT: u64 = 16 << 20;
const CHECKSUM_LIMIT: u64 = 32 << 10;

/// Checks the seed's bridge, checksum inventory and packages against the signed `bridge`, and
/// with `apply` writes the signed bridge in. The hash of the seed's own bridge when it is not the
/// signed one (an update is due), `None` when it is.
pub(super) fn refresh(
    file: &mut File,
    bridge: &GuestBridge,
    apply: bool,
) -> Result<Option<[u8; 32]>, VmError> {
    bridge.validate().map_err(|_| invalid())?;
    file.rewind().map_err(|_| invalid())?;
    let volume = FileSystem::new(file, FsOptions::new()).map_err(|_| invalid())?;
    if volume.fat_type() != FatType::Fat16 || volume.volume_label() != "CIDATA" {
        return Err(invalid());
    }
    let needed = {
        let root = volume.root_dir();
        let mut names = BTreeMap::new();
        for entry in root.iter() {
            let entry = entry.map_err(|_| invalid())?;
            let name = entry.file_name();
            if names.len() >= 4096
                || names
                    .insert(name.to_ascii_lowercase(), (name, entry.is_file()))
                    .is_some()
            {
                return Err(invalid());
            }
        }
        let packages: BTreeSet<_> = bridge
            .packages
            .iter()
            .map(|item| item.name.as_str())
            .collect();
        for (name, regular) in names.values() {
            if name.to_ascii_lowercase().ends_with(".deb")
                && (!regular || !packages.contains(name.as_str()))
            {
                return Err(invalid());
            }
        }
        let check_name = |name: &str| -> Result<(), VmError> {
            match names.get(&name.to_ascii_lowercase()) {
                Some((actual, true)) if actual == name => Ok(()),
                _ => Err(invalid()),
            }
        };
        let hash = |name: &str, limit: u64| -> Result<([u8; 32], u64), VmError> {
            check_name(name)?;
            let mut input = root.open_file(name).map_err(|_| invalid())?;
            let length = input.seek(SeekFrom::End(0)).map_err(|_| invalid())?;
            if length > limit {
                return Err(invalid());
            }
            input.rewind().map_err(|_| invalid())?;
            let mut digest = Sha256::new();
            let mut buffer = [0; 64 << 10];
            loop {
                let count = input.read(&mut buffer).map_err(|_| invalid())?;
                if count == 0 {
                    break;
                }
                digest.update(&buffer[..count]);
            }
            Ok((digest.finalize().into(), length))
        };
        let (previous, length) = hash("cm-bridge", HELPER_LIMIT)?;
        if length < 64 {
            return Err(invalid());
        }
        let mut header = [0; 64];
        root.open_file("cm-bridge")
            .and_then(|mut input| input.read_exact(&mut header))
            .map_err(|_| invalid())?;
        if &header[..6] != b"\x7fELF\x02\x01" || header[18..20] != 62u16.to_le_bytes() {
            return Err(invalid());
        }
        check_name("cm-checksums")?;
        let mut checksums = Vec::new();
        root.open_file("cm-checksums")
            .and_then(|input| input.take(CHECKSUM_LIMIT + 1).read_to_end(&mut checksums))
            .map_err(|_| invalid())?;
        if checksums.len() as u64 > CHECKSUM_LIMIT {
            return Err(invalid());
        }
        let updated = bridge.checksum_file();
        let previous_hex: String = previous.iter().map(|byte| format!("{byte:02x}")).collect();
        let expected = format!("{previous_hex}{}", &updated[64..]);
        if checksums != expected.as_bytes() {
            return Err(invalid());
        }
        for package in &bridge.packages {
            let (digest, length) = hash(&package.name, package.bytes.len() as u64)?;
            if digest != package.sha256 || length != package.bytes.len() as u64 {
                return Err(invalid());
            }
        }
        let needed = previous != bridge.helper_sha256;
        if needed {
            // A FAT the update cannot fit in is refused before anything is written: the write
            // would fail anyway, and the update must not become something a seed can skip.
            let stats = volume.stats().map_err(|_| invalid())?;
            let cluster = u64::from(stats.cluster_size());
            let clusters = |bytes: u64| bytes.div_ceil(cluster);
            let wanted = clusters(bridge.helper.len() as u64) + clusters(updated.len() as u64);
            let held = clusters(length) + clusters(checksums.len() as u64);
            if wanted.saturating_sub(held) > u64::from(stats.free_clusters()) {
                return Err(invalid());
            }
        }
        if apply && needed {
            for (name, bytes) in [
                ("cm-bridge", bridge.helper.as_slice()),
                ("cm-checksums", updated.as_bytes()),
            ] {
                let mut output = root.open_file(name).map_err(|_| invalid())?;
                output.write_all(bytes).map_err(|_| invalid())?;
                output.truncate().map_err(|_| invalid())?;
            }
        }
        needed.then_some(previous)
    };
    if apply {
        volume.unmount().map_err(|_| invalid())?;
    }
    Ok(needed)
}
