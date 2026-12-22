#![allow(clippy::unwrap_used)]

use std::path::Path;

use super::*;
use crate::disk::positional::{read_at, write_all_at};
use crate::disk::samples::{
    SECOND_DATA, SPARSE_LENGTH, dense_bytes, dense_file, go_on, sparse_file,
};
use crate::disk::{allocated_bytes, create_copy, create_sparse_disk, open_uncached};
use crate::sparse::BLOCK_SIZE;

fn read_back(path: &Path) -> Contents {
    read_contents(&open_uncached(path).unwrap(), &mut go_on).unwrap()
}

/// Copies `source` to the new file `path`, which must then hold what the copy was said to hold.
fn copy(source: &File, path: &Path) -> Contents {
    let target = create_copy(path).unwrap();
    let copied = copy_contents(source, &target, &mut go_on).unwrap();
    assert_eq!(read_back(path), copied);
    copied
}

/// What a new file with these bytes holds.
fn contents_of(bytes: &[u8]) -> Contents {
    let file = tempfile::tempfile().unwrap();
    write_all_at(&file, bytes, 0).unwrap();
    read_contents(&file, &mut go_on).unwrap()
}

#[test]
fn a_copy_holds_the_same_with_the_same_holes() {
    let directory = tempfile::tempdir().unwrap();
    let source_path = sparse_file(directory.path());
    let source = File::open(&source_path).unwrap();
    let path = directory.path().join("copy.img");
    let target = create_copy(&path).unwrap();
    let mut read = 0;
    let copied = copy_contents(&source, &target, &mut |bytes| {
        read += bytes;
        ControlFlow::Continue(())
    })
    .unwrap();

    assert_eq!(copied.length, SPARSE_LENGTH);
    assert_eq!(read_back(&path), copied);
    assert!(std::fs::read(&path).unwrap() == std::fs::read(&source_path).unwrap());
    let allocated = allocated_bytes(&source).unwrap();
    assert!(read <= allocated + (128 << 10), "{read} of {allocated}");
    let taken = allocated_bytes(&target).unwrap();
    assert!(taken <= allocated + (1 << 20), "{taken} of {allocated}");
}

#[test]
fn holes_hold_the_same_as_zeros_that_were_written() {
    let directory = tempfile::tempdir().unwrap();
    let sparse = sparse_file(directory.path());
    let written = directory.path().join("written.img");
    std::fs::write(&written, std::fs::read(&sparse).unwrap()).unwrap();
    assert_eq!(read_back(&written), read_back(&sparse));
}

#[test]
fn small_gaps_in_the_data_take_no_room() {
    let directory = tempfile::tempdir().unwrap();
    let source = create_sparse_disk(&directory.path().join("source.img"), 16 << 20).unwrap();
    let block = dense_bytes(BLOCK_SIZE);
    let data = 8 << 20;
    for index in 0..data / BLOCK_SIZE as u64 {
        write_all_at(&source, &block, 2 * index * BLOCK_SIZE as u64).unwrap();
    }
    let path = directory.path().join("copy.img");
    copy(&source, &path);
    let taken = allocated_bytes(&File::open(&path).unwrap()).unwrap();
    assert!(taken <= data + (1 << 20), "{taken} for {data}");
}

#[test]
fn files_of_any_length_are_copied_to_the_last_byte() {
    let directory = tempfile::tempdir().unwrap();
    let block = BLOCK_SIZE;
    for length in [
        0,
        1,
        4095,
        4097,
        block,
        block + 1,
        3 * block + 1234,
        (1 << 20) + 1,
    ] {
        let source = dense_file(directory.path(), length);
        let path = directory.path().join(format!("copy-{length}.img"));
        let target = create_copy(&path).unwrap();
        let mut read = 0;
        let copied = copy_contents(&source, &target, &mut |bytes| {
            read += bytes;
            ControlFlow::Continue(())
        })
        .unwrap();
        assert_eq!((copied.length, read), (length as u64, length as u64));
        assert_eq!(read_back(&path), copied);
        assert!(
            std::fs::read(&path).unwrap() == dense_bytes(length),
            "{length}"
        );
    }
}

#[test]
fn a_file_that_is_one_hole_stays_one() {
    let directory = tempfile::tempdir().unwrap();
    let source = create_sparse_disk(&directory.path().join("source.img"), 32 << 20).unwrap();
    let path = directory.path().join("copy.img");
    assert_eq!(copy(&source, &path).length, 32 << 20);
    let taken = allocated_bytes(&File::open(&path).unwrap()).unwrap();
    assert!(taken < 1 << 20, "{taken}");
}

#[test]
fn data_beyond_4_gib_keeps_its_place() {
    let directory = tempfile::tempdir().unwrap();
    let source = create_sparse_disk(&directory.path().join("source.img"), 5 << 30).unwrap();
    let place = (4 << 30) + (512 << 20) + 7;
    write_all_at(&source, b"far", place).unwrap();
    let path = directory.path().join("copy.img");
    assert_eq!(copy(&source, &path).length, 5 << 30);
    let mut found = [0u8; 3];
    let count = read_at(&File::open(&path).unwrap(), &mut found, place).unwrap();
    assert_eq!((count, &found), (3, b"far"));
}

#[test]
fn one_changed_byte_anywhere_in_the_copy_shows() {
    let directory = tempfile::tempdir().unwrap();
    let source = File::open(sparse_file(directory.path())).unwrap();
    let path = directory.path().join("copy.img");
    let copied = copy(&source, &path);
    let file = File::options().write(true).open(&path).unwrap();
    let set = |byte: u8, place| {
        write_all_at(&file, &[byte], place).unwrap();
        file.sync_all().unwrap();
    };
    let in_the_hole = SECOND_DATA / 2;
    for (place, original) in [(1, b'i'), (in_the_hole, 0), (SPARSE_LENGTH - 1, 0)] {
        set(b'x', place);
        assert_ne!(read_back(&path), copied, "{place}");
        set(original, place);
        assert_eq!(read_back(&path), copied, "{place}");
    }
}

#[test]
fn a_moved_block_and_another_length_show() {
    let mut bytes = vec![0u8; 4 * BLOCK_SIZE];
    bytes[BLOCK_SIZE + 7] = 1;
    let original = contents_of(&bytes);
    assert_eq!(contents_of(&bytes), original);
    let mut moved = vec![0u8; 4 * BLOCK_SIZE];
    moved[2 * BLOCK_SIZE + 7] = 1;
    let mut longer = bytes.clone();
    longer.push(0);
    for other in [&moved[..], &longer[..], &bytes[..4 * BLOCK_SIZE - 1]] {
        assert_ne!(contents_of(other).digest, original.digest);
    }
}

#[test]
fn a_stop_ends_the_work_and_leaves_the_source_alone() {
    let directory = tempfile::tempdir().unwrap();
    let length = 3 << 20;
    let source = dense_file(directory.path(), length);
    let target = create_copy(&directory.path().join("copy.img")).unwrap();
    let mut pieces = 0;
    let mut stop_at_second = |_| {
        pieces += 1;
        if pieces == 2 {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let error = copy_contents(&source, &target, &mut stop_at_second).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    assert_eq!(pieces, 2);
    let error = read_contents(&source, &mut |_| ControlFlow::Break(())).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    assert_eq!(
        read_contents(&source, &mut go_on).unwrap(),
        contents_of(&dense_bytes(length))
    );
}

#[test]
fn a_source_that_changes_meanwhile_is_not_copied() {
    let directory = tempfile::tempdir().unwrap();
    let source_path = sparse_file(directory.path());
    let writer = File::options().write(true).open(&source_path).unwrap();
    let fill_hole: &dyn Fn() = &|| write_all_at(&writer, b"new", SECOND_DATA / 2).unwrap();
    let grow: &dyn Fn() = &|| writer.set_len(SPARSE_LENGTH + 1).unwrap();
    for (index, change) in [fill_hole, grow].into_iter().enumerate() {
        let source = File::open(&source_path).unwrap();
        let target = create_copy(&directory.path().join(format!("copy-{index}.img"))).unwrap();
        let error = copy_contents(&source, &target, &mut |_| {
            change();
            writer.sync_all().unwrap();
            ControlFlow::Continue(())
        })
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData, "{index}");
    }
}

#[test]
fn a_file_that_cannot_be_read_is_an_error() {
    let directory = tempfile::tempdir().unwrap();
    let path = sparse_file(directory.path());
    let unreadable = File::options().write(true).open(&path).unwrap();
    assert!(read_contents(&unreadable, &mut go_on).is_err());
    let target = create_copy(&directory.path().join("copy.img")).unwrap();
    assert!(copy_contents(&unreadable, &target, &mut go_on).is_err());
}

#[test]
fn a_target_that_holds_something_is_refused() {
    let directory = tempfile::tempdir().unwrap();
    let source = dense_file(directory.path(), 10);
    let target = create_copy(&directory.path().join("copy.img")).unwrap();
    write_all_at(&target, b"something", 0).unwrap();
    let error = copy_contents(&source, &target, &mut go_on).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
}

#[test]
fn an_unchecked_copy_holds_the_same() {
    let directory = tempfile::tempdir().unwrap();
    let source = File::open(sparse_file(directory.path())).unwrap();
    let path = directory.path().join("copy.img");
    copy_unchecked(&source, &create_copy(&path).unwrap()).unwrap();
    assert_eq!(
        read_back(&path),
        read_contents(&source, &mut go_on).unwrap()
    );
}
