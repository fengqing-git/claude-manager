//! A page's files checked against the rules and packed as the zip the server takes: regular
//! file entries only, sorted, text deflated and compressed media stored, with its SHA-256. The
//! zip's room is reserved once from the files' sizes and never passes what the server takes,
//! so packing holds at most the files and that much more.

use std::collections::HashSet;
use std::io::{self, Cursor, Seek, SeekFrom, Write};

use sha2::{Digest, Sha256};
use zip::CompressionMethod;
use zip::write::{SimpleFileOptions, ZipWriter};

use super::collect::File;
use super::rules::{self, ENTRY, MAX_BUNDLE_BYTES, MAX_FILES, MAX_PAGE_BYTES, Reason};

/// A packed page, ready to upload.
pub(crate) struct Bundle {
    pub(crate) zip: Vec<u8>,
    pub(crate) sha256: String,
    pub(crate) files: usize,
    /// The files' bytes before packing.
    pub(crate) bytes: u64,
}

impl std::fmt::Debug for Bundle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Bundle")
            .field("size", &self.zip.len())
            .field("files", &self.files)
            .field("bytes", &self.bytes)
            .finish_non_exhaustive()
    }
}

/// Why a page cannot be packed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refused {
    File { path: String, reason: Reason },
    NoEntry,
    TooManyFiles,
    TooLarge,
}

/// Checks every file, then packs them. Blocking.
pub(crate) fn pack(mut files: Vec<File>) -> Result<Bundle, Refused> {
    files.sort_by(|left, right| left.path.cmp(&right.path));
    let mut seen = HashSet::new();
    let mut kinds = Vec::with_capacity(files.len());
    let mut bytes = 0u64;
    for file in &files {
        let kind = rules::check(&file.path, &file.bytes).map_err(|reason| Refused::File {
            path: file.path.clone(),
            reason,
        })?;
        if !seen.insert(file.path.to_ascii_lowercase()) {
            return Err(Refused::File {
                path: file.path.clone(),
                reason: Reason::Duplicate,
            });
        }
        bytes += file.bytes.len() as u64;
        kinds.push(kind);
    }
    // A file may not also be a folder of another, in any case.
    for file in &files {
        let lowered = file.path.to_ascii_lowercase();
        let mut prefix = lowered.as_str();
        while let Some((folder, _)) = prefix.rsplit_once('/') {
            if seen.contains(folder) {
                return Err(Refused::File {
                    path: file.path.clone(),
                    reason: Reason::Duplicate,
                });
            }
            prefix = folder;
        }
    }
    if files.len() > MAX_FILES {
        return Err(Refused::TooManyFiles);
    }
    if bytes > MAX_PAGE_BYTES {
        return Err(Refused::TooLarge);
    }
    if !files.iter().any(|file| file.path == ENTRY) {
        return Err(Refused::NoEntry);
    }
    let room = room(&files, bytes);
    let mut zip = write(&files, &kinds, room).map_err(|error| {
        if !matches!(&error, zip::result::ZipError::Io(error) if error.kind() == io::ErrorKind::FileTooLarge)
        {
            tracing::warn!(%error, "could not pack a share page");
        }
        Refused::TooLarge
    })?;
    let count = files.len();
    drop(files);
    // Text shrinks: give back what it did not use, while the files no longer take room.
    if zip.len() < zip.capacity() / 2 {
        zip.shrink_to_fit();
    }
    let sha256 = Sha256::digest(&zip)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok(Bundle {
        zip,
        sha256,
        files: count,
        bytes,
    })
}

/// Room for the zip of `files`: their bytes, deflate's worst growth (well under 1/1024), two
/// headers with the name per file and the end record, at most what the server takes.
fn room(files: &[File], bytes: u64) -> usize {
    let headers: u64 = files
        .iter()
        .map(|file| 128 + 2 * file.path.len() as u64)
        .sum();
    let room = (bytes + bytes / 1024 + headers + 1024).min(MAX_BUNDLE_BYTES);
    usize::try_from(room).unwrap_or(0)
}

/// The zip being written: room reserved up front, refusing to grow past what the server takes.
struct Capped(Cursor<Vec<u8>>);

impl Write for Capped {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let end = self.0.position() + bytes.len() as u64;
        if end > MAX_BUNDLE_BYTES {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        let buffer = self.0.get_mut();
        let end = usize::try_from(end).map_err(|_| io::Error::from(io::ErrorKind::FileTooLarge))?;
        if end > buffer.capacity() {
            // Only when the estimate fell short; still never past the limit.
            let limit = usize::try_from(MAX_BUNDLE_BYTES).unwrap_or(usize::MAX);
            let wanted = end.max(buffer.capacity().saturating_mul(2)).min(limit);
            buffer.reserve_exact(wanted - buffer.len());
        }
        self.0.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for Capped {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.0.seek(position)
    }
}

fn write(
    files: &[File],
    kinds: &[rules::FileType],
    room: usize,
) -> zip::result::ZipResult<Vec<u8>> {
    let mut zip = ZipWriter::new(Capped(Cursor::new(Vec::with_capacity(room))));
    let plain = SimpleFileOptions::default()
        .unix_permissions(0o644)
        .large_file(false);
    let deflated = plain
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(6));
    // A level means nothing to stored entries, and zip refuses one.
    let stored = plain.compression_method(CompressionMethod::Stored);
    for (file, kind) in files.iter().zip(kinds) {
        let options = if kind.is_compressed { stored } else { deflated };
        zip.start_file(file.path.as_str(), options)?;
        zip.write_all(&file.bytes)?;
    }
    Ok(zip.finish()?.0.into_inner())
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    fn file(path: &str, bytes: &[u8]) -> File {
        File {
            path: path.into(),
            bytes: bytes.to_vec(),
        }
    }

    #[test]
    fn packs_regular_entries_sorted_with_their_digest() {
        let png = b"\x89PNG\r\n\x1a\npixels";
        let bundle = pack(vec![
            file("index.html", "<h1>你好</h1>".repeat(50).as_bytes()),
            file("assets/logo.png", png),
            file("assets/app.js", b"console.log('hi')"),
        ])
        .unwrap();
        assert_eq!(bundle.files, 3);
        assert_eq!(bundle.sha256.len(), 64);
        assert_eq!(
            bundle.sha256,
            Sha256::digest(&bundle.zip)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        );
        let mut archive = zip::ZipArchive::new(Cursor::new(bundle.zip.clone())).unwrap();
        let mut names = Vec::new();
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).unwrap();
            assert!(entry.is_file());
            assert_eq!(entry.unix_mode().map(|mode| mode & 0o777), Some(0o644));
            let expected = if entry.name().unwrap().ends_with(".png") {
                CompressionMethod::Stored
            } else {
                CompressionMethod::Deflated
            };
            assert_eq!(entry.compression(), expected);
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            if entry.name().unwrap() == "assets/logo.png" {
                assert_eq!(bytes, png);
            }
            names.push(entry.name().unwrap().into_owned());
        }
        assert_eq!(names, ["assets/app.js", "assets/logo.png", "index.html"]);
    }

    #[test]
    fn refuses_what_the_server_would() {
        assert_eq!(
            pack(vec![file("about.html", b"x")]).unwrap_err(),
            (Refused::NoEntry)
        );
        assert_eq!(
            pack(vec![file("index.html", b"x"), file("tool.exe", b"MZ")]).unwrap_err(),
            (Refused::File {
                path: "tool.exe".into(),
                reason: Reason::Type
            })
        );
        assert_eq!(
            pack(vec![file("index.html", b"x"), file("Index.HTML", b"y")]).unwrap_err(),
            (Refused::File {
                path: "index.html".into(),
                reason: Reason::Duplicate
            })
        );
        assert_eq!(
            pack(vec![file("index.html", b"x"), file("a b.css", b"y")]).unwrap_err(),
            (Refused::File {
                path: "a b.css".into(),
                reason: Reason::Name
            })
        );
        assert_eq!(
            pack(vec![
                file("index.html", b"x"),
                file("A.css", b"a"),
                file("a.css/b.css", b"b")
            ])
            .unwrap_err(),
            Refused::File {
                path: "a.css/b.css".into(),
                reason: Reason::Duplicate
            }
        );
        let mut many = vec![file("index.html", b"x")];
        many.extend((0..MAX_FILES).map(|index| file(&format!("f{index}.txt"), b"a")));
        assert_eq!(pack(many).unwrap_err(), Refused::TooManyFiles);
        let ten = vec![b'a'; usize::try_from(rules::MAX_FILE_BYTES).unwrap()];
        let large = vec![
            file("index.html", b"x"),
            file("a.txt", &ten),
            file("b.txt", &ten),
        ];
        assert_eq!(pack(large).unwrap_err(), Refused::TooLarge);
    }

    fn noise(length: usize) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.resize(length, 0);
        getrandom::fill(&mut bytes[8..]).unwrap();
        bytes
    }

    #[test]
    fn the_zip_gets_its_room_once_and_never_passes_the_limit() {
        // Two pictures that do not shrink, 20 MiB in all: the zip is just over that.
        let half = usize::try_from(MAX_PAGE_BYTES / 2).unwrap() - 1024;
        let files = vec![
            file("index.html", b"<img src=a.png><img src=b.png>"),
            file("a.png", &noise(half)),
            file("b.png", &noise(half)),
        ];
        let bytes = files.iter().map(|file| file.bytes.len() as u64).sum();
        let room = room(&files, bytes);
        let bundle = pack(files).unwrap();
        assert!(bundle.zip.len() <= room, "{} > {room}", bundle.zip.len());
        assert_eq!(bundle.zip.capacity(), room, "reserved once, never grown");
        assert!(bundle.zip.capacity() as u64 <= MAX_BUNDLE_BYTES);

        // Text shrinks, and the room it did not use is given back.
        let text = "<p>same words again</p>".repeat(100_000);
        let bundle = pack(vec![file("index.html", text.as_bytes())]).unwrap();
        assert!(bundle.zip.capacity() < text.len() / 2);

        // Past the limit the writer stops.
        let mut capped = Capped(Cursor::new(Vec::new()));
        let limit = usize::try_from(MAX_BUNDLE_BYTES).unwrap();
        capped.write_all(&vec![0; limit]).unwrap();
        assert_eq!(capped.0.get_ref().capacity(), limit);
        assert_eq!(
            capped.write(b"x").unwrap_err().kind(),
            io::ErrorKind::FileTooLarge
        );
    }
}
