//! Writing disk images without materialising runs of zeros.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};

pub(crate) const BLOCK_SIZE: usize = 64 * 1024;

/// Positional writer that turns all-zero blocks into holes.
///
/// The file is sized up front, so zeros at its end are a hole too. APFS still
/// zero-fills gaps under about 16 MiB between two writes, which then take room.
pub(crate) struct SparseWriter {
    file: File,
    length: u64,
    position: u64,
}

impl SparseWriter {
    pub(crate) fn new(file: File, length: u64) -> io::Result<Self> {
        #[cfg(windows)]
        crate::qemu::windows::mark_sparse(&file)?;
        file.set_len(length)?;
        Ok(Self {
            file,
            length,
            position: 0,
        })
    }

    pub(crate) fn position(&self) -> u64 {
        self.position
    }

    pub(crate) fn write_block(&mut self, block: &[u8]) -> io::Result<()> {
        let end = self.position + block.len() as u64;
        if end > self.length {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "more data than the declared length",
            ));
        }
        if !is_all_zero(block) {
            self.file.seek(SeekFrom::Start(self.position))?;
            self.file.write_all(block)?;
        }
        self.position = end;
        Ok(())
    }

    /// Checks that exactly the declared length was written and flushes to disk.
    pub(crate) fn finish(self) -> io::Result<File> {
        if self.position != self.length {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.file.sync_all()?;
        Ok(self.file)
    }
}

/// Fills `buffer` completely unless the reader ends first; returns the bytes read.
pub(crate) fn read_block(reader: &mut impl Read, buffer: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match reader.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(count) => filled += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    Ok(filled)
}

pub(crate) fn is_all_zero(block: &[u8]) -> bool {
    // The inner fold has no early exit, so it vectorises; the outer loop still stops early.
    block.chunks(256).all(|chunk| {
        chunk
            .iter()
            .fold(0u8, |accumulator, &byte| accumulator | byte)
            == 0
    })
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;

    #[cfg(unix)]
    use nix::unistd::{Whence, lseek};

    use super::*;

    // APFS only keeps holes of roughly 16 MiB or more once the file is synced,
    // so the data blocks here are far apart.
    #[cfg(unix)]
    #[test]
    fn zero_blocks_become_holes_and_content_round_trips() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("disk.raw");
        let blocks = 2048u64;
        let data_blocks = [512u64, 1600];
        let length = blocks * BLOCK_SIZE as u64 + 100;
        let mut writer = SparseWriter::new(File::create_new(&path).unwrap(), length).unwrap();
        for index in 0..blocks {
            let fill = if data_blocks.contains(&index) { 7 } else { 0 };
            writer.write_block(&vec![fill; BLOCK_SIZE]).unwrap();
        }
        writer.write_block(&[0; 100]).unwrap();
        let file = writer.finish().unwrap();

        let metadata = file.metadata().unwrap();
        assert_eq!(metadata.len(), length);
        assert!(
            metadata.blocks() * 512 < 4 << 20,
            "allocated {} bytes for a {} byte file",
            metadata.blocks() * 512,
            metadata.len()
        );
        let first_data = lseek(&file, 0, Whence::SeekData).unwrap();
        assert_eq!(first_data, 512 * BLOCK_SIZE as i64);
        let content = std::fs::read(&path).unwrap();
        for index in 0..blocks as usize {
            let block = &content[index * BLOCK_SIZE..(index + 1) * BLOCK_SIZE];
            let expected = if data_blocks.contains(&(index as u64)) {
                7
            } else {
                0
            };
            assert!(block.iter().all(|byte| *byte == expected), "block {index}");
        }
    }

    #[test]
    fn rejects_writes_past_the_declared_length() {
        let file = tempfile::tempfile().unwrap();
        let mut writer = SparseWriter::new(file, 10).unwrap();
        writer.write_block(&[1; 8]).unwrap();
        assert!(writer.write_block(&[1; 8]).is_err());
        let file = tempfile::tempfile().unwrap();
        let mut writer = SparseWriter::new(file, 10).unwrap();
        writer.write_block(&[1; 8]).unwrap();
        assert!(writer.finish().is_err());
    }

    #[test]
    fn read_block_fills_across_short_reads() {
        struct Trickle<'a>(&'a [u8]);
        impl Read for Trickle<'_> {
            fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                let count = buffer.len().min(3).min(self.0.len());
                buffer[..count].copy_from_slice(&self.0[..count]);
                self.0 = &self.0[count..];
                Ok(count)
            }
        }
        let mut buffer = [0u8; 10];
        let mut reader = Trickle(b"0123456789abc");
        assert_eq!(read_block(&mut reader, &mut buffer).unwrap(), 10);
        assert_eq!(&buffer, b"0123456789");
        assert_eq!(read_block(&mut reader, &mut buffer).unwrap(), 3);
    }
}
