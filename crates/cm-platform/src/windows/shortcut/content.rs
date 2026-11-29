//! What a command file holds: a copy of a program, an earlier copy of Claude Manager's `cm`
//! that carries its marker, or something else.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

const CHUNK_SIZE: usize = 64 * 1024;
/// Larger files are never searched for the marker; `cm.exe` is far smaller.
const MAX_SEARCHED_SIZE: u64 = 256 * 1024 * 1024;

/// Whether `file` holds exactly the bytes of the regular file at `original`.
pub(super) fn is_copy_of(file: &File, original: &Path) -> io::Result<bool> {
    let original = File::open(original)?;
    if !original.metadata()?.is_file() {
        return Ok(false);
    }
    same_bytes(file, &original)
}

/// Whether `file` contains `needle` anywhere.
pub(super) fn contains(mut file: &File, needle: &[u8]) -> io::Result<bool> {
    if file.metadata()?.len() > MAX_SEARCHED_SIZE {
        return Ok(false);
    }
    file.seek(SeekFrom::Start(0))?;
    reads_into(file, needle)
}

/// Sizes first, then the bytes chunk by chunk.
fn same_bytes(mut a: &File, mut b: &File) -> io::Result<bool> {
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    a.seek(SeekFrom::Start(0))?;
    b.seek(SeekFrom::Start(0))?;
    same_stream(a, b)
}

fn same_stream(mut a: impl Read, mut b: impl Read) -> io::Result<bool> {
    let mut left = vec![0; CHUNK_SIZE];
    let mut right = vec![0; CHUNK_SIZE];
    loop {
        let read = read_full(&mut a, &mut left)?;
        if read_full(&mut b, &mut right)? != read || left[..read] != right[..read] {
            return Ok(false);
        }
        if read == 0 {
            return Ok(true);
        }
    }
}

/// Whether `needle` occurs in what `reader` yields, also across chunk boundaries.
fn reads_into(mut reader: impl Read, needle: &[u8]) -> io::Result<bool> {
    if needle.is_empty() {
        return Ok(true);
    }
    let overlap = needle.len() - 1;
    let mut window = vec![0; overlap + CHUNK_SIZE];
    let mut kept = 0;
    loop {
        let filled = kept + read_full(&mut reader, &mut window[kept..])?;
        if window[..filled]
            .windows(needle.len())
            .any(|candidate| candidate == needle)
        {
            return Ok(true);
        }
        if filled < window.len() {
            return Ok(false);
        }
        // The end of this chunk may hold the start of the needle.
        window.copy_within(filled - overlap..filled, 0);
        kept = overlap;
    }
}

/// Fills `buffer` as far as the input goes; returns how much was read.
fn read_full(reader: &mut impl Read, buffer: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match reader.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(filled)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hands out at most `step` bytes per read, as a slow file can.
    struct Trickle<'a> {
        data: &'a [u8],
        step: usize,
    }

    impl Read for Trickle<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let count = self.step.min(buffer.len()).min(self.data.len());
            buffer[..count].copy_from_slice(&self.data[..count]);
            self.data = &self.data[count..];
            Ok(count)
        }
    }

    #[test]
    fn finds_the_needle_anywhere_also_across_chunks() {
        let needle = crate::COMMAND_MARKER;
        for at in [
            0,
            1,
            CHUNK_SIZE - needle.len(),
            CHUNK_SIZE - 1,
            CHUNK_SIZE,
            CHUNK_SIZE + 7,
            3 * CHUNK_SIZE - 5,
        ] {
            let mut data = vec![b'x'; 3 * CHUNK_SIZE + 100];
            data[at..at + needle.len()].copy_from_slice(needle);
            for step in [1000, CHUNK_SIZE, usize::MAX] {
                let reader = Trickle { data: &data, step };
                assert!(reads_into(reader, needle).unwrap(), "at {at}, step {step}");
            }
            data[at + needle.len() - 1] ^= 1;
            assert!(!reads_into(&data[..], needle).unwrap(), "at {at}");
        }
        assert!(!reads_into(&b""[..], needle).unwrap());
        assert!(!reads_into(&needle[1..], needle).unwrap());
        assert!(reads_into(needle, needle).unwrap());
    }

    #[test]
    fn compares_streams_byte_for_byte() {
        let data: Vec<u8> = (0..3 * CHUNK_SIZE + 3).map(|i| (i % 251) as u8).collect();
        let slow = Trickle {
            data: &data,
            step: 999,
        };
        assert!(same_stream(&data[..], slow).unwrap());
        let mut changed = data.clone();
        changed[2 * CHUNK_SIZE + 1] ^= 1;
        assert!(!same_stream(&data[..], &changed[..]).unwrap());
        assert!(!same_stream(&data[..], &data[..data.len() - 1]).unwrap());
        assert!(same_stream(&b""[..], &b""[..]).unwrap());
    }

    #[test]
    fn copies_of_a_file_are_recognized_through_handles() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("cm.exe");
        let mut program = b"MZ program ".to_vec();
        program.extend_from_slice(crate::COMMAND_MARKER);
        std::fs::write(&original, &program).unwrap();
        let copy = dir.path().join("claude1.exe");
        std::fs::write(&copy, &program).unwrap();
        let other = dir.path().join("other.exe");
        std::fs::write(&other, b"MZ another").unwrap();

        let copy = File::open(copy).unwrap();
        assert!(is_copy_of(&copy, &original).unwrap());
        assert!(contains(&copy, crate::COMMAND_MARKER).unwrap());
        assert!(
            is_copy_of(&copy, &original).unwrap(),
            "reads restart at the beginning"
        );
        let other = File::open(other).unwrap();
        assert!(!is_copy_of(&other, &original).unwrap());
        assert!(!contains(&other, crate::COMMAND_MARKER).unwrap());
        assert!(!is_copy_of(&other, dir.path()).unwrap_or(false));
    }
}
