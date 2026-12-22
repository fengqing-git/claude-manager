#![allow(clippy::unwrap_used)]

use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::ops::ControlFlow;
use std::path::PathBuf;

use pretty_assertions::assert_eq;
use tempfile::TempDir;

use super::*;

const DISK_BYTES: u64 = 64 << 20;
/// Where the disk's second piece of data is; all around it is a hole.
const SECOND_DATA: u64 = 40 << 20;
/// Every file of the original that has to be in a copy.
const FILES: [&str; 6] = [
    "console.log",
    "disk.img",
    "disk.img.pre-qemu",
    "machine-id.bin",
    "seed.img",
    "uefi-vars.fd",
];

/// An account's disk, and an empty folder for a copy.
struct Folders {
    _computer: TempDir,
    from: PathBuf,
    to: PathBuf,
}

impl Folders {
    fn new() -> Self {
        let computer = tempfile::tempdir().unwrap();
        let (from, to) = (computer.path().join("vm"), computer.path().join("copy"));
        std::fs::create_dir(&from).unwrap();
        std::fs::create_dir(&to).unwrap();
        let disk = disk::create_sparse_disk(&from.join("disk.img"), DISK_BYTES).unwrap();
        drop(disk);
        write_at(&from.join("disk.img"), 0, b"first");
        write_at(&from.join("disk.img"), SECOND_DATA, b"second");
        for name in FILES.iter().filter(|name| **name != "disk.img") {
            std::fs::write(from.join(name), format!("{name} of the account")).unwrap();
        }
        Self {
            _computer: computer,
            from,
            to,
        }
    }

    fn copied(&self) -> (Vec<Original>, Vec<Contents>) {
        let originals = survey(&self.from).unwrap();
        let written = copy_all(&self.from, &self.to, &originals, &mut go_on).unwrap();
        (originals, written)
    }
}

fn go_on(_: u64) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

fn write_at(path: &Path, offset: u64, bytes: &[u8]) {
    let mut file = OpenOptions::new().write(true).open(path).unwrap();
    file.seek(SeekFrom::Start(offset)).unwrap();
    file.write_all(bytes).unwrap();
    file.sync_all().unwrap();
}

fn names(originals: &[Original]) -> Vec<&str> {
    originals
        .iter()
        .map(|original| original.name.to_str().unwrap())
        .collect()
}

#[test]
fn everything_but_locks_and_markers_belongs_to_the_disk() {
    let folders = Folders::new();
    for name in [
        "vm.lock",
        "vm.lock.pid",
        "vm.lock.pid.new",
        ".DS_Store",
        ".cm-move.json",
        ".cm-move.json.new",
    ] {
        std::fs::write(folders.from.join(name), "").unwrap();
    }
    let originals = survey(&folders.from).unwrap();
    assert_eq!(names(&originals), FILES);
    let disk = &originals[1];
    assert_eq!(disk.length, DISK_BYTES);
    assert!(disk.allocated < 8 << 20, "{disk:?}");
    assert!(total_allocated(&originals) >= disk.allocated);
}

#[test]
fn what_is_no_plain_file_keeps_a_disk_from_moving_and_is_named() {
    let folders = Folders::new();
    std::fs::create_dir(folders.from.join("snapshots")).unwrap();
    let error = survey(&folders.from).unwrap_err();
    assert!(error.to_string().contains("snapshots"), "{error}");
    std::fs::remove_dir(folders.from.join("snapshots")).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("disk.img", folders.from.join("link.img")).unwrap();
        let error = survey(&folders.from).unwrap_err();
        assert!(error.to_string().contains("link.img"), "{error}");
    }
}

#[test]
fn a_copy_has_every_byte_and_no_more_blocks() {
    let folders = Folders::new();
    let (originals, written) = folders.copied();
    assert!(are_as_written(&folders.to, &originals, &written, &mut go_on).unwrap());
    assert!(is_complete(&folders.to, &originals).unwrap());
    assert!(is_unchanged(&folders.from, &originals).unwrap());
    for name in FILES {
        let (old, new) = (folders.from.join(name), folders.to.join(name));
        assert!(
            std::fs::read(&old).unwrap() == std::fs::read(&new).unwrap(),
            "{name}"
        );
        cm_platform::check_private_file(&File::open(&new).unwrap()).unwrap();
    }
    let copies = survey(&folders.to).unwrap();
    let (old, new) = (total_allocated(&originals), total_allocated(&copies));
    assert!(new <= old + (1 << 20), "{new} for {old}");
}

#[test]
fn one_wrong_byte_in_any_file_is_found() {
    let folders = Folders::new();
    let (originals, written) = folders.copied();
    let last = |name: &str| std::fs::metadata(folders.to.join(name)).unwrap().len() - 1;
    for (name, offset) in [
        ("disk.img", 0),
        ("disk.img", SECOND_DATA + 5),
        // In a hole, and at the very end, which is one too.
        ("disk.img", 20 << 20),
        ("disk.img", DISK_BYTES - 1),
        ("seed.img", 0),
        ("seed.img", last("seed.img")),
        ("uefi-vars.fd", 3),
        ("machine-id.bin", 0),
        ("disk.img.pre-qemu", 1),
    ] {
        let path = folders.to.join(name);
        let mut before = [0];
        let mut file = File::open(&path).unwrap();
        file.seek(SeekFrom::Start(offset)).unwrap();
        file.read_exact(&mut before).unwrap();
        write_at(&path, offset, &[before[0] ^ 1]);
        assert!(
            !are_as_written(&folders.to, &originals, &written, &mut go_on).unwrap(),
            "{name} at {offset}"
        );
        write_at(&path, offset, &before);
        assert!(are_as_written(&folders.to, &originals, &written, &mut go_on).unwrap());
    }
}

#[test]
fn a_copy_that_is_shorter_or_lacks_a_file_is_not_complete() {
    let folders = Folders::new();
    let (originals, _) = folders.copied();
    let seed = folders.to.join("seed.img");
    let whole = std::fs::read(&seed).unwrap();
    std::fs::write(&seed, &whole[1..]).unwrap();
    assert!(!is_complete(&folders.to, &originals).unwrap());
    std::fs::remove_file(&seed).unwrap();
    assert!(!is_complete(&folders.to, &originals).unwrap());
    std::fs::write(&seed, &whole).unwrap();
    assert!(is_complete(&folders.to, &originals).unwrap());
    std::fs::write(folders.to.join("other.img"), "").unwrap();
    assert!(!is_complete(&folders.to, &originals).unwrap());
}

#[test]
fn whatever_happens_to_the_original_meanwhile_is_seen() {
    let folders = Folders::new();
    let before = survey(&folders.from).unwrap();
    assert!(is_unchanged(&folders.from, &before).unwrap());

    // The same length, and in the middle of a hole.
    std::thread::sleep(Duration::from_millis(20));
    write_at(&folders.from.join("disk.img"), 20 << 20, b"x");
    assert!(!is_unchanged(&folders.from, &before).unwrap());

    let before = survey(&folders.from).unwrap();
    std::fs::write(folders.from.join("new.img"), "").unwrap();
    assert!(!is_unchanged(&folders.from, &before).unwrap());
    std::fs::remove_file(folders.from.join("new.img")).unwrap();
    assert!(is_unchanged(&folders.from, &before).unwrap());

    // Another file in its place, whatever it holds.
    let seed = folders.from.join("seed.img");
    let content = std::fs::read(&seed).unwrap();
    std::fs::write(folders.from.join("new.img"), content).unwrap();
    std::fs::rename(folders.from.join("new.img"), &seed).unwrap();
    assert!(!is_unchanged(&folders.from, &before).unwrap());
    let error = copy_all(&folders.from, &folders.to, &before, &mut go_on).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
}

#[test]
fn copying_and_reading_back_stop_when_asked() {
    let folders = Folders::new();
    let (originals, written) = folders.copied();
    let mut stop = |_| ControlFlow::Break(());
    let error = are_as_written(&folders.to, &originals, &written, &mut stop).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    let other = folders.to.join("other");
    std::fs::create_dir(&other).unwrap();
    let error = copy_all(&folders.from, &other, &originals, &mut stop).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Interrupted);
}

#[test]
fn only_another_whole_disk_replaces_the_original() {
    let folders = Folders::new();
    let same = check_replacement(&folders.from, &folders.from).unwrap_err();
    assert!(same.to_string().contains("same folder"), "{same}");
    assert!(check_replacement(&folders.to, &folders.from).is_err());

    folders.copied();
    check_replacement(&folders.to, &folders.from).unwrap();
    let disk = OpenOptions::new()
        .write(true)
        .open(folders.to.join("disk.img"))
        .unwrap();
    disk.set_len(DISK_BYTES * 2).unwrap();
    check_replacement(&folders.to, &folders.from).unwrap();
    disk.set_len(DISK_BYTES - 1).unwrap();
    assert!(check_replacement(&folders.to, &folders.from).is_err());
    disk.set_len(DISK_BYTES).unwrap();
    std::fs::remove_file(folders.to.join("seed.img")).unwrap();
    assert!(check_replacement(&folders.to, &folders.from).is_err());
}

/// Another way to write the same folder must not pass for a second one.
#[cfg(unix)]
#[test]
fn the_same_folder_under_another_name_is_recognized() {
    let folders = Folders::new();
    let link = folders.from.parent().unwrap().join("link");
    std::os::unix::fs::symlink(&folders.from, &link).unwrap();
    assert!(check_replacement(&link, &folders.from).is_err());
}

#[cfg(target_os = "macos")]
#[test]
fn a_clone_is_complete() {
    let folders = Folders::new();
    let originals = survey(&folders.from).unwrap();
    assert!(clone_all(&folders.from, &folders.to, &originals).unwrap());
    assert!(is_complete(&folders.to, &originals).unwrap());
    check_replacement(&folders.to, &folders.from).unwrap();
}

#[test]
fn erasing_can_be_cut_short_and_goes_on_later() {
    let folders = Folders::new();
    let marker = folders.from.join(marker::NAME);
    std::fs::write(&marker, "whose").unwrap();
    let mut erased = 0;
    let stopped = erase(&folders.from, || {
        erased += 1;
        Err(io::ErrorKind::Interrupted.into())
    });
    assert_eq!(stopped.unwrap_err().kind(), io::ErrorKind::Interrupted);
    assert_eq!(erased, 1);
    assert_eq!(survey(&folders.from).unwrap().len(), FILES.len() - 1);
    let mut left = FILES.len() - 1;
    erase(&folders.from, || {
        left -= 1;
        assert!(marker.exists(), "{left} files are still there");
        Ok(())
    })
    .unwrap();
    assert_eq!(left, 0);
    assert!(!folders.from.exists());
}

#[cfg(all(feature = "fake", unix))]
#[test]
fn a_copy_that_does_not_reach_its_disk_fails() {
    let folders = Folders::new();
    let originals = survey(&folders.from).unwrap();
    let fault = gate::fail_flushes_of(&folders.to);
    assert!(copy_all(&folders.from, &folders.to, &originals, &mut go_on).is_err());
    assert!(flush_files(&folders.to).is_err());
    drop(fault);
    flush_files(&folders.to).unwrap();
}
