//! The report's attachments as one zip: the chosen cleaned copies, the screenshots and a
//! `manifest.json` describing them. Only files from the draft's own folder go in.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use zip::CompressionMethod;
use zip::write::{SimpleFileOptions, ZipWriter};

/// One file to pack.
#[derive(Debug, Clone)]
pub(super) struct Entry {
    /// Its path in the zip.
    pub(super) name: String,
    pub(super) path: PathBuf,
    /// Already compressed (PNG): stored as it is.
    pub(super) is_compressed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Packed {
    pub(super) size: u64,
    pub(super) sha256: String,
}

/// Writes the zip at `target`, replacing an earlier one. Blocking.
pub(super) fn write(target: &Path, entries: &[Entry], manifest: &Value) -> io::Result<Packed> {
    let _ = fs::remove_file(target);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut zip = ZipWriter::new(options.open(target)?);
    let plain = SimpleFileOptions::default()
        .unix_permissions(0o644)
        .large_file(false);
    let deflated = plain
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(6));
    // A level means nothing to stored entries, and zip refuses one.
    let stored = plain.compression_method(CompressionMethod::Stored);
    zip.start_file("manifest.json", deflated)
        .map_err(io::Error::other)?;
    serde_json::to_writer_pretty(&mut zip, manifest)?;
    for entry in entries {
        let options = if entry.is_compressed {
            stored
        } else {
            deflated
        };
        zip.start_file(entry.name.as_str(), options)
            .map_err(io::Error::other)?;
        io::copy(&mut BufReader::new(File::open(&entry.path)?), &mut zip)?;
    }
    zip.finish().map_err(io::Error::other)?.sync_all()?;
    digest(target)
}

fn digest(path: &Path) -> io::Result<Packed> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 256 * 1024];
    let mut size = 0u64;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        size += read as u64;
        hasher.update(&buffer[..read]);
    }
    let sha256 = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok(Packed { size, sha256 })
}

/// The manifest's top: format, time, kind and the app; the caller adds the items.
pub(super) fn manifest_head(kind: &str, os: &str) -> Value {
    json!({
        "format": 1,
        "createdAt": jiff::Timestamp::now(),
        "kind": kind,
        "app": {
            "version": cm_proto::VERSION,
            "platform": crate::auth::device::platform(),
            "os": os,
            "arch": std::env::consts::ARCH,
        },
    })
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    #[test]
    fn packs_the_manifest_and_entries() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        fs::write(&log, "line\n".repeat(1000)).unwrap();
        let image = dir.path().join("image");
        fs::write(&image, b"\x89PNG fake").unwrap();
        let target = dir.path().join("bundle.zip");
        let entries = [
            Entry {
                name: "logs/daemon/daemon.2026-11-16.log".into(),
                path: log,
                is_compressed: false,
            },
            Entry {
                name: "images/01.png".into(),
                path: image,
                is_compressed: true,
            },
        ];
        let packed = write(&target, &entries, &json!({"format": 1})).unwrap();
        assert_eq!(packed.size, fs::metadata(&target).unwrap().len());
        assert_eq!(packed.sha256.len(), 64);
        // Writing again replaces it, byte for byte.
        assert_eq!(
            write(&target, &entries, &json!({"format": 1})).unwrap(),
            packed
        );
        let mut zip = zip::ZipArchive::new(File::open(&target).unwrap()).unwrap();
        let names: Vec<String> = (0..zip.len())
            .map(|index| zip.by_index(index).unwrap().name().unwrap().into_owned())
            .collect();
        assert_eq!(
            names,
            [
                "manifest.json",
                "logs/daemon/daemon.2026-11-16.log",
                "images/01.png"
            ]
        );
        let mut text = String::new();
        zip.by_name("logs/daemon/daemon.2026-11-16.log")
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        assert_eq!(text.len(), 5000);
        assert_eq!(
            zip.by_name("images/01.png").unwrap().compression(),
            CompressionMethod::Stored
        );
    }
}
