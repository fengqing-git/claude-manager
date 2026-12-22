//! What a disk file holds, told apart from how it is stored.

use sha2::{Digest, Sha256};

use crate::sparse::BLOCK_SIZE;

/// What a file holds, whatever holes it has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Contents {
    pub length: u64,
    /// SHA-256 over the place, the length and the bytes of every 64 KiB block that is not all
    /// zero, then over the file's length. So holes count the same as zeros and need no reading.
    pub digest: [u8; 32],
}

/// Takes in the blocks of a file from front to back, without those that are all zero.
#[derive(Default)]
pub(super) struct ContentsHasher(Sha256);

impl ContentsHasher {
    /// Adds neighbouring blocks, the first of them at `offset`. Only the file's last may be short.
    pub(super) fn add(&mut self, mut offset: u64, run: &[u8]) {
        for block in run.chunks(BLOCK_SIZE) {
            let length = block.len() as u64;
            self.0.update(offset.to_le_bytes());
            self.0.update(length.to_le_bytes());
            self.0.update(block);
            offset += length;
        }
    }

    pub(super) fn finish(mut self, length: u64) -> Contents {
        self.0.update(length.to_le_bytes());
        Contents {
            length,
            digest: self.0.finalize().into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_does_not_matter_where_a_run_is_cut() {
        let bytes = vec![7u8; 2 * BLOCK_SIZE + 100];
        let (first, others) = bytes.split_at(BLOCK_SIZE);
        let mut whole = ContentsHasher::default();
        whole.add(0, &bytes);
        let mut cut = ContentsHasher::default();
        cut.add(0, first);
        cut.add(BLOCK_SIZE as u64, others);
        let length = bytes.len() as u64;
        assert_eq!(whole.finish(length), cut.finish(length));
    }

    #[test]
    fn a_file_without_data_is_its_length() {
        let contents = ContentsHasher::default().finish(96 << 20);
        let expected: [u8; 32] = Sha256::digest((96u64 << 20).to_le_bytes()).into();
        assert_eq!(contents.length, 96 << 20);
        assert_eq!(contents.digest, expected);
    }
}
