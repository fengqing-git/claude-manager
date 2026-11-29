//! What fatfs does not look at in a Windows seed, read from the FAT16 volume itself: the boot
//! sector's geometry, the root directory past its end marker (Linux before 6.12.115 keeps
//! reading there, and the bootstrap installs every `*.deb` it sees), and whether each root entry
//! owns exactly the clusters its size needs, alone.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

use super::{SEED_BYTES, invalid};
use crate::VmError;

/// The first cluster number a FAT16 chain may hold; values from here mark the end of a chain.
const END_OF_CHAIN: u16 = 0xfff8;
const DIRECTORY: u8 = 0x10;
const VOLUME_LABEL: u8 = 0x08;
const LONG_NAME: u8 = 0x0f;

struct Geometry {
    cluster_bytes: u64,
    fat: u64,
    fat_bytes: u64,
    root: u64,
    root_entries: u64,
    clusters: u64,
}

/// Refuses a seed whose boot sector describes more than the seed's size, whose root directory
/// holds anything after its first end entry, or whose root entries' cluster chains are broken,
/// shared or not the length their sizes need.
pub(super) fn check(file: &mut File) -> Result<(), VmError> {
    let geometry = geometry(file)?;
    let directory = read(file, geometry.root, geometry.root_entries * 32)?;
    let (entries, _) = directory.as_chunks::<32>();
    let end = entries
        .iter()
        .position(|entry| entry[0] == 0)
        .unwrap_or(entries.len());
    if entries[end..].iter().flatten().any(|byte| *byte != 0) {
        return Err(invalid());
    }
    let table = read(file, geometry.fat, geometry.fat_bytes)?;
    let (table, _) = table.as_chunks::<2>();
    let mut owned = vec![false; geometry.clusters as usize + 2];
    for entry in &entries[..end] {
        let attributes = entry[11];
        if entry[0] == 0xe5 || attributes == LONG_NAME || attributes & VOLUME_LABEL != 0 {
            continue;
        }
        let first = u16::from_le_bytes([entry[26], entry[27]]);
        let size = u64::from(u32::from_le_bytes([
            entry[28], entry[29], entry[30], entry[31],
        ]));
        let length = chain(table, &mut owned, first, &geometry)?;
        let needed = size.div_ceil(geometry.cluster_bytes);
        if attributes & DIRECTORY == 0 && length != needed {
            return Err(invalid());
        }
    }
    Ok(())
}

/// The cluster count of the chain from `first`, marking its clusters owned; refuses a cluster
/// out of range, free, bad, already owned or looped.
fn chain(
    table: &[[u8; 2]],
    owned: &mut [bool],
    first: u16,
    geometry: &Geometry,
) -> Result<u64, VmError> {
    if first == 0 {
        return Ok(0);
    }
    let mut cluster = first;
    let mut length = 0;
    loop {
        let index = usize::from(cluster);
        if !(2..owned.len()).contains(&index) || owned[index] {
            return Err(invalid());
        }
        owned[index] = true;
        length += 1;
        let next = u16::from_le_bytes(*table.get(index).ok_or_else(invalid)?);
        if next >= END_OF_CHAIN {
            return Ok(length);
        }
        if next < 2 || u64::from(next) >= geometry.clusters + 2 {
            return Err(invalid());
        }
        cluster = next;
    }
}

fn geometry(file: &mut File) -> Result<Geometry, VmError> {
    let boot = read(file, 0, 512)?;
    let word = |at: usize| u64::from(u16::from_le_bytes([boot[at], boot[at + 1]]));
    let bytes_per_sector = word(0x0b);
    let sectors_per_cluster = u64::from(boot[0x0d]);
    let reserved = word(0x0e);
    let fats = u64::from(boot[0x10]);
    let root_entries = word(0x11);
    let sectors_per_fat = word(0x16);
    let total = match word(0x13) {
        0 => u64::from(u32::from_le_bytes([
            boot[0x20], boot[0x21], boot[0x22], boot[0x23],
        ])),
        total => total,
    };
    if ![512, 1024, 2048, 4096].contains(&bytes_per_sector)
        || !sectors_per_cluster.is_power_of_two()
        || reserved == 0
        || !(1..=2).contains(&fats)
        || root_entries == 0
        || (root_entries * 32) % bytes_per_sector != 0
        || sectors_per_fat == 0
        || total * bytes_per_sector > SEED_BYTES
    {
        return Err(invalid());
    }
    let fat = reserved * bytes_per_sector;
    let fat_bytes = sectors_per_fat * bytes_per_sector;
    let root = fat + fats * fat_bytes;
    let data = root + root_entries * 32;
    let volume = total * bytes_per_sector;
    let cluster_bytes = sectors_per_cluster * bytes_per_sector;
    let clusters = volume.checked_sub(data).ok_or_else(invalid)? / cluster_bytes;
    // FAT16, and a table that has an entry for every cluster.
    if !(4085..65525).contains(&clusters) || (clusters + 2) * 2 > fat_bytes {
        return Err(invalid());
    }
    Ok(Geometry {
        cluster_bytes,
        fat,
        fat_bytes,
        root,
        root_entries,
        clusters,
    })
}

fn read(file: &mut File, offset: u64, length: u64) -> Result<Vec<u8>, VmError> {
    let mut bytes = vec![0; usize::try_from(length).map_err(|_| invalid())?];
    file.seek(SeekFrom::Start(offset))
        .and_then(|_| file.read_exact(&mut bytes))
        .map_err(VmError::io("reading the Windows seed's FAT"))?;
    Ok(bytes)
}
