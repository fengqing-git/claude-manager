//! Zips that are the same for the same files: entries in the byte order of their paths, all
//! deflated at the highest level, dated 1980-01-01 00:00 and readable by everyone, without
//! folder entries or extra fields.

use std::fs;
use std::io::{self, Cursor, Write};
use std::path::Path;

use sha2::{Digest, Sha256};
use zip::write::{SimpleFileOptions, ZipWriter};
use zip::{CompressionMethod, DateTime};

use crate::report::{Artifact, Entry};
use crate::sdk::hex;

/// A zip in memory, with what each of its files holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Zip {
    pub bytes: Vec<u8>,
    /// Every file, in the order of the zip.
    pub entries: Vec<Entry>,
}

impl Zip {
    /// Writes the zip at `file`, through a temporary file next to it.
    pub fn save(&self, file: &Path, kind: &'static str) -> io::Result<Artifact> {
        let dir = file.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(dir)?;
        let mut temporary = tempfile::NamedTempFile::new_in(dir)?;
        temporary.write_all(&self.bytes)?;
        temporary.as_file().sync_all()?;
        temporary.persist(file).map_err(|error| error.error)?;
        Ok(Artifact {
            kind,
            file: file.to_path_buf(),
            size: self.bytes.len() as u64,
            sha256: sha256(&self.bytes),
            files: Some(self.entries.clone()),
        })
    }
}

pub fn sha256(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// Zips the files at `paths` (which need not be sorted), reading each with `read`.
pub fn write(
    paths: &[String],
    mut read: impl FnMut(&str) -> io::Result<Vec<u8>>,
) -> io::Result<Zip> {
    let mut sorted: Vec<&String> = paths.iter().collect();
    sorted.sort_unstable_by(|one, other| one.as_bytes().cmp(other.as_bytes()));
    sorted.dedup();
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(9))
        .last_modified_time(DateTime::default())
        .unix_permissions(0o644)
        .large_file(false);
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let mut entries = Vec::with_capacity(sorted.len());
    for path in sorted {
        let bytes = read(path)?;
        zip.start_file(path.as_str(), options)
            .map_err(io::Error::other)?;
        zip.write_all(&bytes)?;
        entries.push(Entry {
            path: path.clone(),
            size: bytes.len() as u64,
            sha256: sha256(&bytes),
        });
    }
    let bytes = zip.finish().map_err(io::Error::other)?.into_inner();
    Ok(Zip { bytes, entries })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::io::Read;

    use super::*;

    #[test]
    fn the_same_files_give_the_same_zip() {
        let files: BTreeMap<String, Vec<u8>> = [
            ("cm-plugin.json", b"{}".to_vec()),
            ("assets/icon.svg", b"<svg/>".to_vec()),
            ("B.md", "說明".as_bytes().to_vec()),
        ]
        .into_iter()
        .map(|(path, bytes)| (path.to_owned(), bytes))
        .collect();
        let paths: Vec<String> = files.keys().cloned().collect();
        let mut reversed = paths.clone();
        reversed.reverse();
        let read = |path: &str| Ok(files[path].clone());
        let one = write(&paths, read).expect("zip");
        let two = write(&reversed, read).expect("zip");
        assert_eq!(one, two);
        let order: Vec<&str> = one
            .entries
            .iter()
            .map(|entry| entry.path.as_str())
            .collect();
        assert_eq!(order, ["B.md", "assets/icon.svg", "cm-plugin.json"]);
        assert_eq!(one.entries[2].sha256, sha256(b"{}"));

        let mut archive = zip::ZipArchive::new(Cursor::new(one.bytes)).expect("read");
        assert_eq!(archive.len(), 3);
        let mut entry = archive.by_name("B.md").expect("entry");
        assert_eq!(entry.compression(), CompressionMethod::Deflated);
        assert_eq!(entry.unix_mode(), Some(0o100_644));
        assert_eq!(entry.last_modified(), Some(DateTime::default()));
        let mut text = String::new();
        entry.read_to_string(&mut text).expect("text");
        assert_eq!(text, "說明");
    }
}
