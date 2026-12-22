//! Reads the data of a file piece by piece, past the system's cache where the file is open so.

use std::fs::File;
use std::io;
use std::ops::{ControlFlow, Range};

use super::positional::read_at;
use super::ranges::Layout;
use crate::sparse::{BLOCK_SIZE, is_all_zero};

/// What is read at once: whole blocks.
const PIECE_SIZE: usize = 16 * BLOCK_SIZE;
/// Past the cache, Windows reads whole sectors, up to 4 KiB each, to memory aligned like them.
/// A Mac takes any read, but only whole pages, up to 16 KiB each, go around the cache.
const ALIGNMENT: usize = 16 << 10;

/// Told how many bytes each piece had; `Break` ends the work with `ErrorKind::Interrupted`.
pub type Step<'a> = &'a mut dyn FnMut(u64) -> ControlFlow<()>;

/// Hands `take` every run of blocks that are not all zero, from front to back and with its
/// place. A run ends at the latest with the piece it was read in.
pub(super) fn each_run(
    file: &File,
    layout: &Layout,
    step: Step<'_>,
    mut take: impl FnMut(u64, &[u8]) -> io::Result<()>,
) -> io::Result<()> {
    let mut buffer = AlignedBuffer::new();
    for range in &layout.data {
        let mut offset = range.start;
        while offset < range.end {
            let wanted = (range.end - offset).min(PIECE_SIZE as u64) as usize;
            let piece = buffer.fill(file, offset, wanted)?;
            for run in data_runs(piece) {
                take(offset + run.start as u64, &piece[run])?;
            }
            offset += wanted as u64;
            if step(wanted as u64).is_break() {
                return Err(io::ErrorKind::Interrupted.into());
            }
        }
    }
    Ok(())
}

/// The stretches of neighbouring blocks in `piece` that are not all zero.
fn data_runs(piece: &[u8]) -> Vec<Range<usize>> {
    let mut runs: Vec<Range<usize>> = Vec::new();
    for (index, block) in piece.chunks(BLOCK_SIZE).enumerate() {
        if is_all_zero(block) {
            continue;
        }
        let start = index * BLOCK_SIZE;
        let end = start + block.len();
        match runs.last_mut() {
            Some(run) if run.end == start => run.end = end,
            _ => runs.push(start..end),
        }
    }
    runs
}

/// Room for one piece that starts at a multiple of [`ALIGNMENT`].
struct AlignedBuffer {
    memory: Vec<u8>,
    start: usize,
}

impl AlignedBuffer {
    fn new() -> Self {
        let memory = vec![0u8; PIECE_SIZE + ALIGNMENT];
        let address = memory.as_ptr().addr();
        Self {
            start: address.next_multiple_of(ALIGNMENT) - address,
            memory,
        }
    }

    /// Reads `wanted` bytes, at most a piece, from the start of a block at `offset`. Fails when
    /// the file ends before that.
    fn fill(&mut self, file: &File, offset: u64, wanted: usize) -> io::Result<&[u8]> {
        // The end of the file is asked for in whole sectors too, and brings what there is.
        let asked = wanted.next_multiple_of(ALIGNMENT);
        let room = &mut self.memory[self.start..self.start + asked];
        let mut filled = 0;
        while filled < wanted {
            // Read again from the last boundary where a read was cut short.
            let from = filled - filled % ALIGNMENT;
            let reached = from + read_at(file, &mut room[from..], offset + from as u64)?;
            if reached <= filled {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            filled = reached;
        }
        Ok(&room[..wanted])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::samples::{dense_bytes, dense_file};

    #[test]
    fn neighbouring_blocks_with_data_make_one_run() {
        let mut piece = vec![0u8; 5 * BLOCK_SIZE + 10];
        piece[BLOCK_SIZE] = 1;
        piece[3 * BLOCK_SIZE - 1] = 1;
        piece[5 * BLOCK_SIZE + 9] = 1;
        assert_eq!(
            data_runs(&piece),
            [
                BLOCK_SIZE..3 * BLOCK_SIZE,
                5 * BLOCK_SIZE..5 * BLOCK_SIZE + 10
            ]
        );
        assert!(data_runs(&piece[..BLOCK_SIZE]).is_empty());
    }

    #[test]
    fn a_file_that_ends_too_early_is_an_error() {
        let directory = tempfile::tempdir().unwrap();
        let file = dense_file(directory.path(), 5000);
        let mut buffer = AlignedBuffer::new();
        let piece = buffer.fill(&file, 0, 5000).unwrap();
        assert!(piece.as_ptr().addr().is_multiple_of(ALIGNMENT));
        assert!(piece == dense_bytes(5000));
        let error = buffer.fill(&file, 0, 5001).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
        let error = buffer.fill(&file, BLOCK_SIZE as u64, 1).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    }
}
