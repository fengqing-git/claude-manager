use std::io::{Cursor, Write};

use sha2::{Digest, Sha256};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::*;

const LIMITS: Limits = Limits::for_zip(50 * 1024 * 1024);

/// A file of a test package: its path and contents.
type Content<'a> = (&'a str, &'a [u8]);

fn zip_of(files: &[Content<'_>]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (path, bytes) in files {
        writer
            .start_file(*path, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

/// The signed list of `files`, as the store's document has it.
struct List(Vec<(String, u64, String)>);

impl List {
    fn of(files: &[Content<'_>]) -> Self {
        Self(
            files
                .iter()
                .map(|(path, bytes)| {
                    (
                        (*path).to_owned(),
                        bytes.len() as u64,
                        hex(&Sha256::digest(bytes)),
                    )
                })
                .collect(),
        )
    }

    fn listed(&self) -> Vec<Listed<'_>> {
        self.0
            .iter()
            .map(|(path, size, sha256)| Listed {
                path,
                size: *size,
                sha256,
            })
            .collect()
    }
}

struct Attempt {
    folder: TempDir,
    into: std::path::PathBuf,
}

fn attempt(zip: &[u8], list: &List) -> (Attempt, Result<(), UnpackError>) {
    attempt_with(zip, list, LIMITS, &CancellationToken::new())
}

fn attempt_with(
    zip: &[u8],
    list: &List,
    limits: Limits,
    cancel: &CancellationToken,
) -> (Attempt, Result<(), UnpackError>) {
    let folder = TempDir::new().unwrap();
    let archive = folder.path().join("package.zip");
    std::fs::write(&archive, zip).unwrap();
    let into = folder.path().join("unpacked");
    std::fs::create_dir(&into).unwrap();
    let result = unpack(&archive, &into, &list.listed(), limits, cancel);
    (Attempt { folder, into }, result)
}

const PACKAGE: &[Content<'static>] = &[
    ("cm-plugin.json", b"{}"),
    ("plugin.wasm", b"\0asm"),
    ("ui/index.html", b"<p>hi</p>"),
    ("ui/js/app.js", b"1"),
    ("assets/icon.png", b"png"),
];

#[test]
fn unpacks_exactly_the_listed_files() {
    let (attempt, result) = attempt(&zip_of(PACKAGE), &List::of(PACKAGE));
    result.unwrap();
    for (path, bytes) in PACKAGE {
        assert_eq!(std::fs::read(attempt.into.join(path)).unwrap(), *bytes);
    }
    let mut names: Vec<String> = walk(&attempt.into);
    names.sort();
    let mut expected: Vec<String> = PACKAGE.iter().map(|(path, _)| (*path).into()).collect();
    expected.sort();
    assert_eq!(names, expected);
    drop(attempt.folder);
}

fn walk(root: &Path) -> Vec<String> {
    let mut files = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let relative = path.strip_prefix(root).unwrap();
                files.push(relative.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    files
}

#[test]
fn skips_folder_entries() {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .add_directory("ui/", SimpleFileOptions::default())
        .unwrap();
    writer
        .start_file("ui/index.html", SimpleFileOptions::default())
        .unwrap();
    writer.write_all(b"<p>").unwrap();
    let zip = writer.finish().unwrap().into_inner();
    let (_, result) = attempt(&zip, &List::of(&[("ui/index.html", b"<p>")]));
    result.unwrap();
}

#[test]
fn refuses_a_file_the_document_does_not_list() {
    let mut files = PACKAGE.to_vec();
    files.push(("ui/extra.js", b"evil()"));
    let (_, result) = attempt(&zip_of(&files), &List::of(PACKAGE));
    assert!(matches!(result, Err(UnpackError::Unexpected)), "{result:?}");
}

#[test]
fn refuses_a_package_missing_a_listed_file() {
    let (_, result) = attempt(&zip_of(&PACKAGE[1..]), &List::of(PACKAGE));
    assert!(matches!(result, Err(UnpackError::Missing)), "{result:?}");
}

#[test]
fn refuses_a_file_whose_hash_or_size_differs() {
    let mut tampered = PACKAGE.to_vec();
    tampered[1] = ("plugin.wasm", b"\0bad");
    let (_, result) = attempt(&zip_of(&tampered), &List::of(PACKAGE));
    assert!(matches!(result, Err(UnpackError::Differs)), "{result:?}");

    tampered[1] = ("plugin.wasm", b"\0asm and more");
    let (_, result) = attempt(&zip_of(&tampered), &List::of(PACKAGE));
    assert!(matches!(result, Err(UnpackError::Differs)), "{result:?}");
}

#[test]
fn refuses_symbolic_links() {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .add_symlink("ui/index.html", "/etc/passwd", SimpleFileOptions::default())
        .unwrap();
    let zip = writer.finish().unwrap().into_inner();
    // Even listed with the link's own bytes, a link is no file.
    let (_, result) = attempt(&zip, &List::of(&[("ui/index.html", b"/etc/passwd")]));
    assert!(matches!(result, Err(UnpackError::Link)), "{result:?}");
}

#[test]
fn refuses_special_files() {
    let mut zip = zip_of(&[("ui/index.html", b"<p>")]);
    // A FIFO: file type 0o010000 in the upper half of the external attributes.
    patch_central(&mut zip, "ui/index.html", |header| {
        header[38..42].copy_from_slice(&((0o010_644_u32) << 16).to_le_bytes());
    });
    let (_, result) = attempt(&zip, &List::of(&[("ui/index.html", b"<p>")]));
    assert!(matches!(result, Err(UnpackError::Link)), "{result:?}");
}

#[test]
fn refuses_names_that_reach_outside() {
    for name in [
        "../escape.js",
        "/etc/escape",
        "ui/../../escape",
        "ui\\..\\escape",
        "./a",
    ] {
        let zip = zip_of(&[(name, b"x")]);
        let (attempt, result) = attempt(&zip, &List::of(&[("ui/a.js", b"x")]));
        assert!(
            matches!(result, Err(UnpackError::BadName)),
            "{name}: {result:?}"
        );
        assert!(!attempt.folder.path().join("escape.js").exists());
        assert!(walk(&attempt.into).is_empty());
    }
}

#[test]
fn refuses_a_list_with_names_that_reach_outside() {
    let files: &[Content<'_>] = &[("../escape.js", b"x")];
    let (_, result) = attempt(&zip_of(files), &List::of(files));
    assert!(matches!(result, Err(UnpackError::BadName)), "{result:?}");
}

#[test]
fn refuses_two_entries_of_one_name() {
    let mut zip = zip_of(&[("ui/a.js", b"1"), ("ui/b.js", b"2")]);
    replace_all(&mut zip, b"ui/b.js", b"ui/a.js");
    let (_, result) = attempt(&zip, &List::of(&[("ui/a.js", b"1")]));
    assert!(matches!(result, Err(UnpackError::Duplicate)), "{result:?}");
}

#[test]
fn refuses_names_that_differ_only_in_case() {
    let files: &[Content<'_>] = &[("ui/app.js", b"1"), ("ui/App.js", b"2")];
    let (_, result) = attempt(&zip_of(files), &List::of(files));
    assert!(matches!(result, Err(UnpackError::Duplicate)), "{result:?}");

    let (_, result) = attempt(
        &zip_of(&[("UI/app.js", b"1")]),
        &List::of(&[("ui/app.js", b"1")]),
    );
    assert!(matches!(result, Err(UnpackError::Unexpected)), "{result:?}");
}

#[test]
fn refuses_a_file_that_is_also_a_folder() {
    let files: &[Content<'_>] = &[("ui", b"1"), ("ui/app.js", b"2")];
    let (_, result) = attempt(&zip_of(files), &List::of(files));
    assert!(matches!(result, Err(UnpackError::Duplicate)), "{result:?}");

    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .add_directory("ui/app.js/", SimpleFileOptions::default())
        .unwrap();
    writer
        .start_file("ui/app.js", SimpleFileOptions::default())
        .unwrap();
    writer.write_all(b"2").unwrap();
    let zip = writer.finish().unwrap().into_inner();
    let (_, result) = attempt(&zip, &List::of(&[("ui/app.js", b"2")]));
    assert!(matches!(result, Err(UnpackError::Duplicate)), "{result:?}");
}

#[test]
fn refuses_too_many_entries() {
    let names: Vec<String> = (0..=MAX_ENTRIES)
        .map(|index| format!("ui/{index}.js"))
        .collect();
    let files: Vec<Content<'_>> = names.iter().map(|name| (name.as_str(), &b""[..])).collect();
    let zip = zip_of(&files);
    let (_, result) = attempt(&zip, &List::of(&files[..10]));
    assert!(
        matches!(result, Err(UnpackError::TooManyEntries)),
        "{result:?}"
    );
    let (_, result) = attempt(&zip, &List::of(&files));
    assert!(
        matches!(result, Err(UnpackError::TooManyEntries)),
        "a list that long is refused before the zip is read: {result:?}"
    );
}

#[test]
fn refuses_a_package_that_is_or_unpacks_to_too_much() {
    let zip = zip_of(PACKAGE);
    let small = Limits::for_zip(zip.len() as u64 - 1);
    let (_, result) = attempt_with(&zip, &List::of(PACKAGE), small, &CancellationToken::new());
    assert!(matches!(result, Err(UnpackError::TooLarge)), "{result:?}");

    let big = vec![0_u8; 100_000];
    let files: &[Content<'_>] = &[("plugin.wasm", &big)];
    let tight = Limits {
        zip: 50 * 1024 * 1024,
        unpacked: 99_999,
    };
    let (_, result) = attempt_with(
        &zip_of(files),
        &List::of(files),
        tight,
        &CancellationToken::new(),
    );
    assert!(matches!(result, Err(UnpackError::TooLarge)), "{result:?}");
}

#[test]
fn refuses_compression_it_does_not_read() {
    let mut zip = zip_of(&[("ui/index.html", b"<p>")]);
    // Method 12 is bzip2, in the local header (offset 8) and the central header (offset 10).
    patch_local(&mut zip, "ui/index.html", |header| {
        header[8..10].copy_from_slice(&12_u16.to_le_bytes())
    });
    patch_central(&mut zip, "ui/index.html", |header| {
        header[10..12].copy_from_slice(&12_u16.to_le_bytes());
    });
    let (_, result) = attempt(&zip, &List::of(&[("ui/index.html", b"<p>")]));
    assert!(matches!(result, Err(UnpackError::NotZip)), "{result:?}");
}

#[test]
fn refuses_what_is_no_zip() {
    let (_, result) = attempt(b"not a zip at all, not even close", &List::of(&[]));
    assert!(matches!(result, Err(UnpackError::NotZip)), "{result:?}");
    let (_, result) = attempt(b"", &List::of(&[]));
    assert!(matches!(result, Err(UnpackError::NotZip)), "{result:?}");
}

#[test]
fn stops_when_cancelled() {
    let cancel = CancellationToken::new();
    cancel.cancel();
    let (_, result) = attempt_with(&zip_of(PACKAGE), &List::of(PACKAGE), LIMITS, &cancel);
    assert!(matches!(result, Err(UnpackError::Cancelled)), "{result:?}");
    assert_eq!(UnpackError::Cancelled.reason(), None);
}

#[test]
fn ignores_the_permissions_the_zip_asks_for() {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file(
            "bin/aarch64-apple-darwin/tool",
            SimpleFileOptions::default().unix_permissions(0o4777),
        )
        .unwrap();
    writer.write_all(b"#!").unwrap();
    let zip = writer.finish().unwrap().into_inner();
    let (attempt, result) = attempt(&zip, &List::of(&[("bin/aarch64-apple-darwin/tool", b"#!")]));
    result.unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(attempt.into.join("bin/aarch64-apple-darwin/tool"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(
            mode & 0o7111,
            0,
            "no setuid and nothing executable: {mode:o}"
        );
    }
    drop(attempt);
}

/// Changes the central directory header of the entry `name`.
fn patch_central(zip: &mut [u8], name: &str, change: impl FnOnce(&mut [u8])) {
    let at = find_header(zip, b"PK\x01\x02", 28, 46, name);
    change(&mut zip[at..at + 46]);
}

/// Changes the local header of the entry `name`.
fn patch_local(zip: &mut [u8], name: &str, change: impl FnOnce(&mut [u8])) {
    let at = find_header(zip, b"PK\x03\x04", 26, 30, name);
    change(&mut zip[at..at + 30]);
}

fn find_header(
    zip: &[u8],
    signature: &[u8],
    length_at: usize,
    name_at: usize,
    name: &str,
) -> usize {
    (0..zip.len() - name_at)
        .find(|at| {
            &zip[*at..at + 4] == signature && {
                let length = u16::from_le_bytes([zip[at + length_at], zip[at + length_at + 1]]);
                zip.get(at + name_at..at + name_at + usize::from(length)) == Some(name.as_bytes())
            }
        })
        .expect("the entry is in the zip")
}

fn replace_all(zip: &mut [u8], from: &[u8], to: &[u8]) {
    assert_eq!(from.len(), to.len());
    let mut at = 0;
    while let Some(found) = zip[at..]
        .windows(from.len())
        .position(|window| window == from)
    {
        zip[at + found..at + found + to.len()].copy_from_slice(to);
        at += found + to.len();
    }
}
