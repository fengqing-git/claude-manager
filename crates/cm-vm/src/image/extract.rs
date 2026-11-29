//! Streams `disk.raw` out of the cloud image archive into a sparse file.

use std::fs::File;
use std::io::BufReader;
use std::path::{Component, Path};

use sha2::{Digest, Sha512};

use super::ImageError;
use super::digest::Sha512Digest;
use crate::sparse::{self, SparseWriter};

const DISK_ENTRY: &str = "disk.raw";
const PROGRESS_STEP: u64 = 64 << 20;

pub(crate) struct ExtractedDisk {
    pub size: u64,
    pub digest: Sha512Digest,
}

/// Decompresses `archive` (tar inside xz) and writes its single `disk.raw`
/// entry to `destination`, which must not exist yet. Other entries are ignored.
pub(crate) fn extract_disk(
    archive: &Path,
    destination: &Path,
    max_size: u64,
    progress: &dyn Fn(u64, u64),
) -> Result<ExtractedDisk, ImageError> {
    let file = File::open(archive).map_err(ImageError::io("opening the image archive"))?;
    let decoder =
        liblzma::read::XzDecoder::new_multi_decoder(BufReader::with_capacity(1 << 20, file));
    let mut tar = tar::Archive::new(decoder);
    let mut extracted = None;
    for entry in tar.entries().map_err(archive_error)? {
        let mut entry = entry.map_err(archive_error)?;
        let path = entry.path().map_err(archive_error)?.into_owned();
        if !is_disk_entry(&path) {
            tracing::debug!(path = %path.display(), "skipping archive entry");
            continue;
        }
        if extracted.is_some() {
            return Err(ImageError::Archive(format!("more than one {DISK_ENTRY}")));
        }
        let entry_type = entry.header().entry_type();
        if !(entry_type.is_file() || entry_type.is_gnu_sparse()) {
            return Err(ImageError::Archive(format!(
                "{DISK_ENTRY} is not a regular file"
            )));
        }
        let size = entry.size();
        if size > max_size {
            return Err(ImageError::TooLarge {
                what: "base disk",
                limit: max_size,
            });
        }
        let output =
            File::create_new(destination).map_err(ImageError::io("creating the base disk"))?;
        let digest = copy_sparse(&mut entry, output, size, progress)?;
        extracted = Some(ExtractedDisk { size, digest });
    }
    extracted.ok_or_else(|| ImageError::Archive(format!("no {DISK_ENTRY} in the archive")))
}

fn copy_sparse(
    reader: &mut impl std::io::Read,
    output: File,
    expected_size: u64,
    progress: &dyn Fn(u64, u64),
) -> Result<Sha512Digest, ImageError> {
    let mut writer =
        SparseWriter::new(output, expected_size).map_err(ImageError::io("sizing the base disk"))?;
    let mut hasher = Sha512::new();
    let mut buffer = vec![0u8; sparse::BLOCK_SIZE];
    let mut reported = 0u64;
    loop {
        let count = sparse::read_block(reader, &mut buffer).map_err(archive_error)?;
        if count == 0 {
            break;
        }
        let block = &buffer[..count];
        hasher.update(block);
        writer.write_block(block).map_err(|error| {
            if error.kind() == std::io::ErrorKind::InvalidData {
                ImageError::Archive(format!("{DISK_ENTRY} is longer than its header says"))
            } else {
                ImageError::io("writing the base disk")(error)
            }
        })?;
        if writer.position() - reported >= PROGRESS_STEP {
            reported = writer.position();
            progress(reported, expected_size);
        }
    }
    if writer.position() != expected_size {
        return Err(ImageError::Archive(format!("{DISK_ENTRY} ended early")));
    }
    writer
        .finish()
        .map_err(ImageError::io("flushing the base disk"))?;
    progress(expected_size, expected_size);
    Sha512Digest::from_slice(&hasher.finalize())
        .ok_or_else(|| ImageError::Archive("unexpected digest length".into()))
}

fn is_disk_entry(path: &Path) -> bool {
    let mut components = path
        .components()
        .filter(|component| *component != Component::CurDir);
    matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(name)), None) if name == DISK_ENTRY
    )
}

fn archive_error(error: std::io::Error) -> ImageError {
    ImageError::Archive(error.to_string())
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn build_archive(directory: &Path, entries: &[(&str, &[u8])]) -> std::path::PathBuf {
        let path = directory.join("image.tar.xz");
        let encoder = liblzma::write::XzEncoder::new(File::create(&path).unwrap(), 1);
        let mut builder = tar::Builder::new(encoder);
        for (name, data) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder.append_data(&mut header, name, *data).unwrap();
        }
        builder
            .into_inner()
            .unwrap()
            .finish()
            .unwrap()
            .flush()
            .unwrap();
        path
    }

    fn disk_content() -> Vec<u8> {
        let mut data = vec![0u8; 8 * sparse::BLOCK_SIZE + 512];
        data[sparse::BLOCK_SIZE..sparse::BLOCK_SIZE + 4].copy_from_slice(b"boot");
        data[7 * sparse::BLOCK_SIZE] = 1;
        data
    }

    #[test]
    fn extracts_disk_sparsely_and_hashes_expanded_bytes() {
        let directory = tempfile::tempdir().unwrap();
        let content = disk_content();
        let archive = build_archive(
            directory.path(),
            &[("./README", b"x"), ("disk.raw", &content)],
        );
        let destination = directory.path().join("disk.raw");

        let extracted = extract_disk(&archive, &destination, 1 << 30, &|_, _| {}).unwrap();

        assert_eq!(extracted.size, content.len() as u64);
        assert_eq!(
            Some(extracted.digest),
            Sha512Digest::from_slice(&Sha512::digest(&content))
        );
        assert_eq!(std::fs::read(&destination).unwrap(), content);
    }

    #[test]
    fn rejects_archive_without_disk() {
        let directory = tempfile::tempdir().unwrap();
        let archive = build_archive(directory.path(), &[("other.raw", b"x")]);
        let result = extract_disk(
            &archive,
            &directory.path().join("disk.raw"),
            1 << 30,
            &|_, _| {},
        );
        assert!(matches!(result, Err(ImageError::Archive(_))));
    }

    #[test]
    fn rejects_oversized_disk() {
        let directory = tempfile::tempdir().unwrap();
        let archive = build_archive(directory.path(), &[("disk.raw", &disk_content())]);
        let result = extract_disk(
            &archive,
            &directory.path().join("disk.raw"),
            1024,
            &|_, _| {},
        );
        assert!(matches!(result, Err(ImageError::TooLarge { .. })));
    }

    #[test]
    fn rejects_nested_disk_paths() {
        assert!(is_disk_entry(Path::new("./disk.raw")));
        assert!(!is_disk_entry(Path::new("sub/disk.raw")));
        assert!(!is_disk_entry(Path::new("../disk.raw")));
        assert!(!is_disk_entry(Path::new("/disk.raw")));
    }
}
