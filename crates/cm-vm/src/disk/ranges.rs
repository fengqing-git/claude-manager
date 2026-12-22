//! Where a file may hold data. Only that is ever read: most of a disk was never written.
//!
//! What is taken for a hole here is missing from a copy without anyone noticing, so a hole is
//! only what the file system calls one, and every error is an error.

use std::fs::File;
use std::io;
use std::ops::Range;

use crate::sparse::BLOCK_SIZE;

const BLOCK: u64 = BLOCK_SIZE as u64;

/// How a file system says that it does not know holes.
#[cfg(unix)]
const CANNOT_TELL: &[i32] = &[libc::EINVAL, libc::ENOTSUP, libc::EOPNOTSUPP];
#[cfg(windows)]
const CANNOT_TELL: &[i32] = &[
    windows_sys::Win32::Foundation::ERROR_INVALID_FUNCTION as i32,
    windows_sys::Win32::Foundation::ERROR_NOT_SUPPORTED as i32,
];

/// How long a file is, and which parts of it may hold data.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Layout {
    pub(super) length: u64,
    /// From front to back and apart from each other. They are whole blocks, of which the file's
    /// last may be short.
    pub(super) data: Vec<Range<u64>>,
}

impl Layout {
    pub(super) fn of(file: &File) -> io::Result<Self> {
        // A Mac may take data for a hole that is still in the cache only. Windows counts such
        // data, and flushes no file that is open just for reading.
        #[cfg(unix)]
        file.sync_all()?;
        let length = file.metadata()?.len();
        let data = list(length, |rest| next_data(file, rest))?;
        Ok(Self { length, data })
    }
}

/// Asks `next` for the first data in what is left of the file until there is none.
fn list(
    length: u64,
    mut next: impl FnMut(Range<u64>) -> io::Result<Option<Range<u64>>>,
) -> io::Result<Vec<Range<u64>>> {
    let mut data: Vec<Range<u64>> = Vec::new();
    let mut position = 0;
    while position < length {
        let found = match next(position..length) {
            Ok(Some(found)) => whole_blocks(&found, length),
            Ok(None) => break,
            // Later on it is a failure like any other: the start had an answer.
            Err(error) if position == 0 && cannot_tell(&error) => 0..length,
            Err(error) => return Err(error),
        };
        if found.is_empty() || found.end <= position {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the file has data where it should not",
            ));
        }
        position = found.end;
        match data.last_mut() {
            Some(last) if found.start <= last.end => last.end = found.end,
            _ => data.push(found),
        }
    }
    Ok(data)
}

fn cannot_tell(error: &io::Error) -> bool {
    error
        .raw_os_error()
        .is_some_and(|code| CANNOT_TELL.contains(&code))
}

/// `found` widened to whole blocks, within a file of `length` bytes.
fn whole_blocks(found: &Range<u64>, length: u64) -> Range<u64> {
    let start = found.start / BLOCK * BLOCK;
    let end = found.end.min(length).next_multiple_of(BLOCK).min(length);
    start..end
}

/// The first part of `rest`, which ends where the file does, that may hold data.
#[cfg(unix)]
fn next_data(file: &File, rest: Range<u64>) -> io::Result<Option<Range<u64>>> {
    use nix::errno::Errno;
    use nix::unistd::{Whence, lseek};

    let from = rest.start as i64;
    let start = match lseek(file, from, Whence::SeekData) {
        Ok(start) => start,
        // A disk that was pulled out answers the same, but does not confirm the hole.
        Err(Errno::ENXIO) if lseek(file, from, Whence::SeekHole)? == from => return Ok(None),
        Err(errno) => return Err(errno.into()),
    };
    let end = lseek(file, start, Whence::SeekHole)?;
    Ok(Some(start as u64..end as u64))
}

#[cfg(windows)]
fn next_data(file: &File, rest: Range<u64>) -> io::Result<Option<Range<u64>>> {
    super::windows::first_allocated(file, rest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::create_sparse_disk;
    use crate::disk::positional::write_all_at;
    use crate::disk::samples::{SECOND_DATA, SPARSE_LENGTH, dense_file, sparse_file};

    fn total(layout: &Layout) -> u64 {
        layout
            .data
            .iter()
            .map(|range| range.end - range.start)
            .sum()
    }

    #[test]
    fn data_is_found_in_whole_blocks_and_large_holes_are_left_out() {
        let directory = tempfile::tempdir().unwrap();
        let file = File::open(sparse_file(directory.path())).unwrap();
        let layout = Layout::of(&file).unwrap();
        assert_eq!(layout.length, SPARSE_LENGTH);
        for place in [0, SECOND_DATA] {
            assert!(layout.data.iter().any(|range| range.contains(&place)));
        }
        for range in &layout.data {
            assert!(range.start.is_multiple_of(BLOCK) && range.end.is_multiple_of(BLOCK));
        }
        assert!(total(&layout) < 8 << 20, "{layout:?}");
        assert_eq!(Layout::of(&file).unwrap(), layout);
    }

    #[test]
    fn a_file_without_holes_is_one_range_up_to_its_end() {
        let directory = tempfile::tempdir().unwrap();
        let length = 3 * BLOCK + 5;
        let layout = Layout::of(&dense_file(directory.path(), length as usize)).unwrap();
        assert_eq!(layout.length, length);
        assert_eq!(layout.data.len(), 1);
        assert_eq!(layout.data[0], 0..length);
    }

    #[test]
    fn a_file_that_is_one_hole_or_empty_has_no_data() {
        let directory = tempfile::tempdir().unwrap();
        let hole = create_sparse_disk(&directory.path().join("hole.img"), 32 << 20).unwrap();
        let expected = Layout {
            length: 32 << 20,
            data: Vec::new(),
        };
        assert_eq!(Layout::of(&hole).unwrap(), expected);
        let empty = Layout::of(&tempfile::tempfile().unwrap()).unwrap();
        assert_eq!((empty.length, empty.data.len()), (0, 0));
    }

    #[test]
    fn data_nobody_flushed_yet_is_found() {
        let directory = tempfile::tempdir().unwrap();
        let path = sparse_file(directory.path());
        let file = File::open(&path).unwrap();
        let writer = File::options().write(true).open(&path).unwrap();
        let place = SECOND_DATA / 2;
        write_all_at(&writer, b"new", place).unwrap();
        let layout = Layout::of(&file).unwrap();
        assert!(layout.data.iter().any(|range| range.contains(&place)));
    }

    #[test]
    fn data_beyond_4_gib_is_found() {
        let directory = tempfile::tempdir().unwrap();
        let file = create_sparse_disk(&directory.path().join("large.img"), 5 << 30).unwrap();
        let place = (4 << 30) + (512 << 20) + 7;
        write_all_at(&file, b"far", place).unwrap();
        let layout = Layout::of(&file).unwrap();
        assert!(layout.data.iter().any(|range| range.contains(&place)));
        assert!(total(&layout) < 8 << 20, "{layout:?}");
    }

    #[test]
    fn ranges_grow_to_whole_blocks_but_not_past_the_end() {
        let length = 10 * BLOCK + 5;
        let widened = |found| whole_blocks(&found, length);
        assert_eq!(widened(1..2), 0..BLOCK);
        assert_eq!(widened(BLOCK - 1..BLOCK + 1), 0..2 * BLOCK);
        assert_eq!(widened(3 * BLOCK..5 * BLOCK), 3 * BLOCK..5 * BLOCK);
        assert_eq!(widened(10 * BLOCK + 1..length), 10 * BLOCK..length);
        assert_eq!(widened(10 * BLOCK..u64::MAX), 10 * BLOCK..length);
    }

    /// What a file of ten blocks is listed as after these answers, with a hole at the end.
    fn listed(answers: Vec<io::Result<Option<Range<u64>>>>) -> io::Result<Vec<Range<u64>>> {
        let mut answers = answers.into_iter();
        list(10 * BLOCK, |_| answers.next().unwrap_or(Ok(None)))
    }

    #[test]
    fn ranges_that_touch_become_one() {
        let ranges = listed(vec![
            Ok(Some(5..6)),
            Ok(Some(BLOCK + 5..2 * BLOCK)),
            Ok(Some(5 * BLOCK..5 * BLOCK + 1)),
        ]);
        assert_eq!(ranges.unwrap(), [0..2 * BLOCK, 5 * BLOCK..6 * BLOCK]);
    }

    #[test]
    fn only_the_first_answer_can_be_that_holes_are_unknown() {
        let unknown = || Err(io::Error::from_raw_os_error(CANNOT_TELL[0]));
        let ranges = listed(vec![unknown()]).unwrap();
        assert_eq!(ranges.len(), 1);
        assert_eq!(ranges[0], 0..10 * BLOCK);
        let error = listed(vec![Ok(Some(0..BLOCK)), unknown()]).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(CANNOT_TELL[0]));
    }

    #[test]
    fn answers_that_make_no_sense_are_errors() {
        let back = vec![Ok(Some(0..2 * BLOCK)), Ok(Some(0..BLOCK))];
        let nothing = vec![Ok(Some(BLOCK..BLOCK))];
        let outside = vec![Ok(Some(11 * BLOCK..12 * BLOCK))];
        for answers in [back, nothing, outside] {
            let error = listed(answers).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        }
    }

    #[test]
    fn only_a_missing_ability_means_that_holes_are_unknown() {
        for code in CANNOT_TELL {
            assert!(cannot_tell(&io::Error::from_raw_os_error(*code)));
        }
        #[cfg(unix)]
        let failures = [libc::EIO, libc::ENXIO, libc::EBADF];
        // Access denied, a failed read, and a device that is gone.
        #[cfg(windows)]
        let failures = [5, 30, 55];
        for code in failures {
            assert!(!cannot_tell(&io::Error::from_raw_os_error(code)));
        }
        assert!(!cannot_tell(&io::ErrorKind::UnexpectedEof.into()));
    }
}
