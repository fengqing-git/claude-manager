use super::super::pipeline::{self, Block};
use super::*;

#[derive(Default)]
pub(in crate::account_archive) struct Budget {
    logical: u64,
    stored: u64,
    extents: usize,
}

pub(in crate::account_archive) fn scan_open_file(
    file: File,
    name: String,
    budget: &mut Budget,
    token: &CancellationToken,
    progress: &Progress,
) -> Result<Entry> {
    let metadata = file.metadata()?;
    require(metadata.is_file(), "not a regular file")?;
    platform::check_file(&file, &metadata)?;
    scan_checked_file(file, name, budget, token, progress)
}

/// For a file its caller has already held to a stricter or different policy. The file is read
/// ahead on a helper thread while this one hashes it; progress counts the bytes passed over,
/// holes included.
pub(in crate::account_archive) fn scan_checked_file(
    file: File,
    name: String,
    budget: &mut Budget,
    token: &CancellationToken,
    progress: &Progress,
) -> Result<Entry> {
    let metadata = file.metadata()?;
    let size = metadata.len();
    budget.logical = budget
        .logical
        .checked_add(size)
        .ok_or(ArchiveError::Invalid("size overflow"))?;
    require(
        budget.logical <= MAX_LOGICAL,
        "files exceed logical size limit",
    )?;
    let original = identity(&file)?;
    let modified = file.metadata()?.modified()?;
    let mut extents = Vec::new();
    let mut hash = digest(size);
    pipeline::read_ahead(
        |feeder| read_data_blocks(&file, size, token, feeder),
        |drain| {
            let mut passed = 0;
            while let Some(Block {
                buffer,
                offset,
                length,
            }) = drain.next()?
            {
                let bytes = &buffer[..length];
                if !pipeline::is_zero(bytes) {
                    let extent = Extent {
                        offset,
                        length: length as u32,
                    };
                    add_extent(&mut hash, &extent, bytes);
                    budget.extents += 1;
                    budget.stored += u64::from(extent.length);
                    require(
                        budget.extents <= MAX_EXTENTS && budget.stored <= MAX_STORED,
                        "files exceed stored size limit",
                    )?;
                    extents.push(extent);
                }
                drain.recycle(buffer);
                let reached = offset + length as u64;
                progress.advance(reached - passed);
                passed = reached;
            }
            progress.advance(size.saturating_sub(passed));
            Ok(())
        },
    )?;
    unchanged(
        identity(&file)? == original
            && file.metadata()?.len() == size
            && file.metadata()?.modified()? == modified,
        "source changed during export",
    )?;
    #[cfg(unix)]
    let executable = {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o100 != 0
    };
    #[cfg(not(unix))]
    let executable = false;
    Ok(Entry {
        path: name,
        directory: false,
        executable,
        size,
        content_hash: hex(&hash.finalize()),
        extents,
        source: Some(SourceGuard {
            identity: original,
            modified,
            override_path: None,
            original_disk: None,
        }),
    })
}

/// Reads every block that may hold data, skipping holes the file system reports.
fn read_data_blocks(
    mut file: &File,
    size: u64,
    token: &CancellationToken,
    feeder: &mut pipeline::Feeder,
) -> Result<()> {
    let mut offset = 0;
    while offset < size {
        cancelled(token)?;
        offset = data_block(file, offset, size)?;
        if offset >= size {
            break;
        }
        let length = (size - offset).min(BLOCK as u64) as usize;
        let Some(mut buffer) = feeder.buffer() else {
            return Ok(());
        };
        file.seek(SeekFrom::Start(offset))?;
        file.read_exact(&mut buffer[..length])?;
        if !feeder.send(Block {
            buffer,
            offset,
            length,
        }) {
            return Ok(());
        }
        offset += length as u64;
    }
    Ok(())
}

fn data_block(file: &File, offset: u64, size: u64) -> Result<u64> {
    #[cfg(unix)]
    {
        use nix::errno::Errno;
        use nix::unistd::{Whence, lseek};
        match lseek(file, offset as i64, Whence::SeekData) {
            Ok(found) => return Ok((found as u64 / BLOCK as u64) * BLOCK as u64),
            Err(Errno::ENXIO) => return Ok(size),
            Err(Errno::EINVAL | Errno::ENOTSUP) => {}
            Err(error) => return Err(std::io::Error::from(error).into()),
        }
    }
    #[cfg(not(unix))]
    let _ = (file, size);
    Ok(offset)
}
