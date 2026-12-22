//! What the files of an account's Linux disk hold.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hasher};
use std::io;
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::Path;

use nix::errno::Errno;
use nix::unistd::{Whence, lseek};

/// What is no part of an account's Linux: the lock of the VM, and what says which move a folder
/// is of, also while that is written.
const NOT_LINUX: [&str; 3] = ["vm.lock", ".cm-move.json", ".cm-move.json.new"];

fn each_file<T>(folder: &Path, look: impl Fn(&Path) -> T) -> BTreeMap<String, T> {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        if !NOT_LINUX.contains(&name.as_str()) {
            found.insert(name, look(&entry.path()));
        }
    }
    found
}

/// What the files in a folder hold: the length of each, and a digest of what in it is not zero,
/// so that holes do not matter.
pub type Contents = BTreeMap<String, (u64, u64)>;

pub fn contents(folder: &Path) -> Contents {
    each_file(folder, held)
}

/// Which files are in a folder and when each last changed: the same as long as nothing wrote to
/// them.
pub type Stamps = BTreeMap<String, (u64, i64, i64)>;

pub fn stamps(folder: &Path) -> Stamps {
    each_file(folder, |path| {
        let metadata = fs::symlink_metadata(path).unwrap();
        (metadata.ino(), metadata.mtime(), metadata.mtime_nsec())
    })
}

fn held(path: &Path) -> (u64, u64) {
    const BLOCK: u64 = 4096;
    const ZEROS: [u8; BLOCK as usize] = [0; BLOCK as usize];
    let file = File::open(path).unwrap();
    // A Mac may take for a hole what is still on its way to the disk.
    file.sync_all().unwrap();
    let length = file.metadata().unwrap().len();
    let mut digest = DefaultHasher::new();
    let mut offset = 0;
    while let Some((start, end)) = next_data(&file, offset) {
        offset = offset.max(start / BLOCK * BLOCK);
        while offset < end {
            let mut block = ZEROS;
            let size = usize::try_from((length - offset).min(BLOCK)).unwrap();
            file.read_exact_at(&mut block[..size], offset).unwrap();
            if block != ZEROS {
                digest.write_u64(offset);
                digest.write(&block);
            }
            offset += BLOCK;
        }
    }
    (length, digest.finish())
}

/// Where the next data from `offset` on begins and ends.
fn next_data(file: &File, offset: u64) -> Option<(u64, u64)> {
    let find = |from: u64, whence| match lseek(file, i64::try_from(from).unwrap(), whence) {
        Ok(found) => Some(u64::try_from(found).unwrap()),
        Err(Errno::ENXIO) => None,
        Err(error) => panic!("{error}"),
    };
    let start = find(offset, Whence::SeekData)?;
    Some((start, find(start, Whence::SeekHole)?))
}

/// Writes to the disk here and there as Linux does, past 4 GiB and at the very end too, and to
/// the firmware's variables. Older versions left more files, and whatever there is belongs to the
/// disk. Something else for every `byte`.
pub fn write_as_linux(folder: &Path, byte: u8) {
    let disk = File::options()
        .write(true)
        .open(folder.join("disk.img"))
        .unwrap();
    let end = disk.metadata().unwrap().len();
    for offset in [0, (3 << 20) + 4096, 5 << 30, end - 100] {
        disk.write_all_at(&[byte; 100], offset).unwrap();
    }
    for name in ["uefi-vars.fd", "machine-id.bin", "disk.img.pre-qemu"] {
        fs::write(folder.join(name), [byte; 700]).unwrap();
    }
}

/// Turns over one byte of a file, without which it would be the same.
pub fn spoil(file: &Path, offset: u64) {
    let opened = File::options().read(true).write(true).open(file).unwrap();
    let mut byte = [0];
    opened.read_exact_at(&mut byte, offset).unwrap();
    opened.write_all_at(&[!byte[0]], offset).unwrap();
}

/// What the marker of a move says a folder is, if it has one.
pub fn marked(folder: &Path) -> Option<String> {
    let text = match fs::read(folder.join(".cm-move.json")) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
        read => read.unwrap(),
    };
    let marker: serde_json::Value = serde_json::from_slice(&text).unwrap();
    Some(marker["state"].as_str().unwrap().to_owned())
}

/// The names of what is in a folder; none when it is not there.
pub fn names(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut names: Vec<String> = entries
        .map(|entry| entry.file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}
