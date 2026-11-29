//! The reader program run on this computer standing in for Linux, against real folders:
//! order, dot-entries, links, special files and the limits; and the frames it writes.

use std::os::unix::fs::symlink;
use std::path::Path;

use super::*;
use crate::mcp::host_linux::HostLinux;

async fn read_at(path: &Path) -> Result<Collected, Unreadable> {
    read(&HostLinux, path.to_str().unwrap()).await
}

fn write(root: &Path, path: &str, bytes: &[u8]) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, bytes).unwrap();
}

fn folder() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("site");
    std::fs::create_dir(&root).unwrap();
    (dir, root)
}

#[tokio::test]
async fn reads_a_folder_in_order_and_skips_dot_entries() {
    let (_dir, root) = folder();
    write(&root, "index.html", b"<h1>hi</h1>");
    write(&root, "assets/app.js", b"console.log(1)");
    write(&root, "assets/img/logo.png", b"\x89PNG\r\n\x1a\nxx");
    write(&root, ".git/config", b"[core]");
    write(&root, "assets/.DS_Store", b"junk");
    write(&root, "empty.txt", b"");
    let collected = read_at(&root).await.unwrap();
    let paths: Vec<&str> = collected
        .files
        .iter()
        .map(|file| file.path.as_str())
        .collect();
    assert_eq!(
        paths,
        [
            "assets/app.js",
            "assets/img/logo.png",
            "empty.txt",
            "index.html"
        ]
    );
    assert_eq!(collected.files[3].bytes, b"<h1>hi</h1>");
    assert!(collected.files[2].bytes.is_empty());
    assert_eq!(collected.skipped, [".git", "assets/.DS_Store"]);
    assert_eq!(collected.skipped_count, 2);
    for file in &collected.files {
        assert_eq!(file.bytes.capacity(), file.bytes.len(), "{}", file.path);
    }
}

#[tokio::test]
async fn the_given_path_may_be_a_dot_folder_whose_dot_entries_are_skipped() {
    let (_dir, root) = folder();
    let site = root.join(".cache/site");
    write(&site, "index.html", b"<p>built</p>");
    write(&site, ".hidden.css", b"x");
    let collected = read_at(&site).await.unwrap();
    assert_eq!(collected.files.len(), 1);
    assert_eq!(collected.skipped, [".hidden.css"]);
    let collected = read_at(&root.join(".cache")).await.unwrap();
    assert_eq!(collected.files[0].path, "site/index.html");
}

#[tokio::test]
async fn many_dot_entries_are_counted_but_few_named() {
    let (_dir, root) = folder();
    write(&root, "index.html", b"x");
    for index in 0..25 {
        write(&root, &format!(".d{index:02}"), b"");
    }
    let collected = read_at(&root).await.unwrap();
    assert_eq!(collected.skipped.len(), SKIPPED_SHOWN);
    assert_eq!(collected.skipped[0], ".d00");
    assert_eq!(collected.skipped_count, 25);
}

#[tokio::test]
async fn a_single_page_becomes_the_index() {
    let (_dir, root) = folder();
    write(&root, "report.HTML", b"<p>report</p>");
    let collected = read_at(&root.join("report.HTML")).await.unwrap();
    assert_eq!(
        collected.files,
        [File {
            path: "index.html".into(),
            bytes: b"<p>report</p>".to_vec()
        }]
    );
    write(&root, "notes.txt", b"plain");
    assert_eq!(
        read_at(&root.join("notes.txt")).await,
        Err(Unreadable::NotPage)
    );
    assert_eq!(read_at(&root.join("gone")).await, Err(Unreadable::Missing));
}

#[tokio::test]
async fn links_and_special_files_are_refused() {
    let (_dir, root) = folder();
    write(&root, "index.html", b"x");
    symlink("/etc/hosts", root.join("hosts.txt")).unwrap();
    assert_eq!(
        read_at(&root).await,
        Err(Unreadable::Entry {
            path: "hosts.txt".into(),
            reason: rules::Reason::Link
        })
    );
    std::fs::remove_file(root.join("hosts.txt")).unwrap();
    std::fs::create_dir(root.join("real")).unwrap();
    symlink(root.join("real"), root.join("alias")).unwrap();
    assert!(matches!(
        read_at(&root).await,
        Err(Unreadable::Entry { reason: rules::Reason::Link, path }) if path == "alias"
    ));
    std::fs::remove_file(root.join("alias")).unwrap();
    nix::unistd::mkfifo(&root.join("real/pipe.txt"), nix::sys::stat::Mode::S_IRWXU).unwrap();
    assert_eq!(
        read_at(&root).await,
        Err(Unreadable::Entry {
            path: "real/pipe.txt".into(),
            reason: rules::Reason::Special
        })
    );
    // The given path itself: a link to a folder, and a pipe.
    let other = root.parent().unwrap().join("other");
    symlink(&root, &other).unwrap();
    assert!(matches!(
        read_at(&other).await,
        Err(Unreadable::Entry {
            reason: rules::Reason::Link,
            ..
        })
    ));
    assert!(matches!(
        read_at(&root.join("real/pipe.txt")).await,
        Err(Unreadable::Entry {
            reason: rules::Reason::Special,
            ..
        })
    ));
}

#[tokio::test]
async fn the_limits_hold_in_linux() {
    let (_dir, root) = folder();
    write(&root, "index.html", b"x");
    let big = std::fs::File::create(root.join("big.mp4")).unwrap();
    big.set_len(MAX_FILE_BYTES + 1).unwrap();
    assert_eq!(
        read_at(&root).await,
        Err(Unreadable::Entry {
            path: "big.mp4".into(),
            reason: rules::Reason::Size
        })
    );
    big.set_len(MAX_FILE_BYTES).unwrap();
    for index in 0..2 {
        let more = std::fs::File::create(root.join(format!("more{index}.mp4"))).unwrap();
        more.set_len(MAX_FILE_BYTES / 2 + 1).unwrap();
    }
    assert_eq!(read_at(&root).await, Err(Unreadable::TooLarge));

    let (_dir, root) = folder();
    for index in 0..=MAX_FILES {
        write(&root, &format!("f{index:03}.txt"), b"a");
    }
    assert_eq!(read_at(&root).await, Err(Unreadable::TooManyFiles));

    let (_dir, root) = folder();
    write(&root, "a/b/c/d/e/f/g/ok.txt", b"deep enough");
    assert!(read_at(&root).await.is_ok());
    write(&root, "a/b/c/d/e/f/g/h/no.txt", b"too deep");
    assert_eq!(
        read_at(&root).await,
        Err(Unreadable::TooDeep("a/b/c/d/e/f/g/h".into()))
    );

    let (_dir, root) = folder();
    for index in 0..=MAX_ENTRIES {
        std::fs::create_dir(root.join(format!(".d{index}"))).unwrap();
    }
    assert_eq!(read_at(&root).await, Err(Unreadable::TooManyEntries));
}

fn frame(tag: u8, payload: &[u8]) -> Vec<u8> {
    let mut bytes = vec![tag];
    bytes.extend_from_slice(&u32::try_from(payload.len()).unwrap().to_be_bytes());
    bytes.extend_from_slice(payload);
    bytes
}

/// A file record: its size, then its path.
fn file_frame(size: u64, path: &[u8]) -> Vec<u8> {
    let mut payload = size.to_be_bytes().to_vec();
    payload.extend_from_slice(path);
    frame(b'F', &payload)
}

fn started() -> Frames {
    let mut frames = Frames::default();
    frames.push(&frame(b'K', b"dir")).unwrap();
    frames
}

#[test]
fn frames_are_checked_as_they_arrive() {
    let mut stream = frame(b'K', b"dir");
    stream.extend(file_frame(3, b"index.html"));
    stream.extend(frame(b'D', b"<p>"));
    stream.extend(frame(b'Z', b""));
    let mut frames = Frames::default();
    for byte in &stream {
        frames.push(std::slice::from_ref(byte)).unwrap();
    }
    let collected = frames.finish().unwrap();
    assert_eq!(collected.files[0].bytes, b"<p>");

    let mut frames = Frames::default();
    assert!(
        frames.push(&frame(b'D', b"x")).is_err(),
        "data before a file"
    );
    assert!(started().push(&frame(b'Q', b"")).is_err());
    assert!(Frames::default().push(&frame(b'K', b"link")).is_err());
    assert!(started().finish().is_err(), "no end record");
    let mut huge = vec![b'D'];
    huge.extend_from_slice(&u32::MAX.to_be_bytes());
    assert!(Frames::default().push(&huge).is_err());
    assert_eq!(
        started().push(&file_frame(1, b"bad\xffname.txt")),
        Err(Unreadable::Entry {
            path: "bad\u{fffd}name.txt".into(),
            reason: rules::Reason::Name
        })
    );
}

#[test]
fn each_kind_of_record_has_its_own_length() {
    for (tag, longest) in [
        (b'K', 4),
        (b'F', 8 + 4096),
        (b'D', 64 * 1024),
        (b'S', 4096),
        (b'X', 16 + 4096),
        (b'Z', 0),
    ] {
        // Refused from the header alone, before the payload is buffered.
        let mut header = vec![tag];
        header.extend_from_slice(&u32::try_from(longest + 1).unwrap().to_be_bytes());
        assert_eq!(
            started().push(&header),
            Err(broken()),
            "{}",
            char::from(tag)
        );
    }
    let mut unknown = vec![b'Q'];
    unknown.extend_from_slice(&1u32.to_be_bytes());
    assert_eq!(Frames::default().push(&unknown), Err(broken()));
}

#[test]
fn a_file_gets_the_room_it_declared_and_no_more() {
    let mut frames = started();
    frames.push(&file_frame(5, b"a.txt")).unwrap();
    assert_eq!(frames.read.files[0].bytes.capacity(), 5);
    frames.push(&frame(b'D', b"abc")).unwrap();
    frames.push(&frame(b'D', b"de")).unwrap();
    assert_eq!(
        frames.push(&frame(b'D', b"f")),
        Err(broken()),
        "past its size"
    );

    // A file that shrank while it was read is taken as it is.
    let mut frames = started();
    frames.push(&file_frame(5, b"a.txt")).unwrap();
    frames.push(&frame(b'D', b"ab")).unwrap();
    frames.push(&file_frame(0, b"b.txt")).unwrap();
    frames.push(&frame(b'Z', b"")).unwrap();
    assert_eq!(frames.finish().unwrap().files[0].bytes, b"ab");

    assert_eq!(
        started().push(&file_frame(MAX_FILE_BYTES + 1, b"big.mp4")),
        Err(Unreadable::Entry {
            path: "big.mp4".into(),
            reason: rules::Reason::Size
        })
    );
    let mut frames = started();
    frames.push(&file_frame(MAX_FILE_BYTES, b"a.mp4")).unwrap();
    frames.push(&file_frame(MAX_FILE_BYTES, b"b.mp4")).unwrap();
    assert_eq!(
        frames.push(&file_frame(1, b"c.txt")),
        Err(Unreadable::TooLarge)
    );
    let mut frames = started();
    for index in 0..MAX_FILES {
        frames
            .push(&file_frame(0, format!("f{index}.txt").as_bytes()))
            .unwrap();
    }
    assert_eq!(
        frames.push(&file_frame(0, b"one-more.txt")),
        Err(Unreadable::TooManyFiles)
    );
    let long = "a".repeat(rules::MAX_PATH_CHARS + 1);
    assert_eq!(
        started().push(&file_frame(1, long.as_bytes())),
        Err(Unreadable::Entry {
            path: long,
            reason: rules::Reason::Name
        })
    );
}

#[test]
fn names_from_linux_are_cut_before_they_are_decoded() {
    let Err(Unreadable::Entry { path, .. }) = started().push(&file_frame(1, &[0xff; 4000])) else {
        panic!("a name that is not UTF-8 is refused");
    };
    assert_eq!(path.chars().count(), 512);
    let mut refusal = b"link ".to_vec();
    refusal.extend_from_slice(&[b'a'; 4000]);
    let Err(Unreadable::Entry { path, reason }) = started().push(&frame(b'X', &refusal)) else {
        panic!("a refusal names its entry");
    };
    assert_eq!((path.len(), reason), (512, rules::Reason::Link));
}

#[test]
fn skipped_entries_are_counted_up_to_the_most_a_walk_looks_at() {
    let mut frames = started();
    for index in 0..MAX_ENTRIES {
        frames
            .push(&frame(b'S', format!(".{index}").as_bytes()))
            .unwrap();
    }
    assert_eq!(frames.read.skipped.len(), SKIPPED_SHOWN);
    assert_eq!(frames.read.skipped_count, MAX_ENTRIES);
    assert_eq!(
        frames.push(&frame(b'S', b".more")),
        Err(Unreadable::TooManyEntries)
    );
}
