use super::*;

fn folder() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("chats").join("h1");
    (dir, folder)
}

fn lines_of(bytes: &[u8]) -> Vec<&[u8]> {
    let mut lines: Vec<&[u8]> = bytes.split(|&byte| byte == b'\n').collect();
    assert_eq!(
        lines.pop(),
        Some(&b""[..]),
        "every line ends with a newline"
    );
    lines
}

fn all(log: &LineLog, after: u64) -> LinePage {
    log.read(after, usize::MAX).unwrap()
}

/// What the bridge says, a line at a time, of every length up to a few hundred bytes.
fn bridge_lines(count: usize) -> Vec<Vec<u8>> {
    (0..count)
        .map(|index| {
            let text = "對話 😀 x".repeat(index % 23);
            format!("{{\"type\":\"text\",\"seq\":{index},\"text\":\"{text}\"}}").into_bytes()
        })
        .collect()
}

#[test]
fn numbers_whole_lines_from_one_however_the_output_is_cut() {
    let lines = bridge_lines(300);
    let mut stream: Vec<u8> = lines
        .iter()
        .flat_map(|line| [&line[..], b"\n"].concat())
        .collect();
    stream.extend_from_slice(b"{\"unfinished\"");
    for piece_size in [1, 2, 7, 100, 4096, stream.len()] {
        let (_dir, folder) = folder();
        let mut log = LineLog::create(folder).unwrap();
        let mut next = 1;
        for piece in stream.chunks(piece_size) {
            let added = log.append(piece).unwrap();
            assert_eq!(added.from, next, "pieces of {piece_size}");
            assert_eq!(lines_of(&added.bytes).len() as u64, added.count);
            next += added.count;
        }
        assert_eq!((log.first(), log.next()), (1, 301));
        let page = all(&log, 0);
        assert_eq!((page.lines.from, page.lines.count), (1, 300));
        assert_eq!((page.first, page.next), (1, 301));
        assert_eq!(lines_of(&page.lines.bytes), lines, "pieces of {piece_size}");
    }
}

#[test]
fn reads_after_a_number_and_from_the_first_kept_when_asked_for_older() {
    let (_dir, folder) = folder();
    let mut log = LineLog::create(folder).unwrap();
    log.append(b"one\ntwo\nthree\nfour\n").unwrap();
    let page = all(&log, 2);
    assert_eq!((page.lines.from, page.lines.count), (3, 2));
    assert_eq!(page.lines.bytes, b"three\nfour\n");
    let page = all(&log, 4);
    assert_eq!((page.lines.from, page.lines.count, page.next), (5, 0, 5));
    assert!(page.lines.bytes.is_empty());
    assert_eq!(all(&log, 99).lines.count, 0);
    // A page holds about `max_bytes`, and at least one line.
    let page = log.read(0, 9).unwrap();
    assert_eq!(page.lines.bytes, b"one\ntwo\n");
    let page = log.read(0, 1).unwrap();
    assert_eq!(page.lines.bytes, b"one\n");
}

#[test]
fn keeps_two_files_and_the_numbers_go_on_across_them() {
    let (_dir, folder) = folder();
    let mut log = LineLog::with_segment(folder.clone(), 4096).unwrap();
    let lines = bridge_lines(2000);
    let mut rotations = 0;
    let mut first = log.first();
    for line in &lines {
        let added = log.append(&[&line[..], b"\n"].concat()).unwrap();
        assert_eq!(added.count, 1);
        if log.first() != first {
            rotations += 1;
            first = log.first();
        }
    }
    assert!(rotations > 20, "{rotations}");
    assert_eq!(log.next(), 2001);
    let page = all(&log, 0);
    assert_eq!(page.lines.from, log.first());
    assert_eq!(page.lines.from + page.lines.count, 2001);
    let start = usize::try_from(page.lines.from - 1).unwrap();
    assert_eq!(lines_of(&page.lines.bytes), lines[start..]);
    // Read across the two files, from inside the older one.
    let page = all(&log, log.first() + 2);
    assert_eq!(page.lines.from, log.first() + 3);
    assert_eq!(lines_of(&page.lines.bytes), lines[start + 3..]);
    let sizes: u64 = [CURRENT, OLDER]
        .iter()
        .map(|name| fs::metadata(folder.join(name)).unwrap().len())
        .sum();
    assert!(sizes <= 2 * 4096, "{sizes}");
}

#[test]
fn a_line_longer_than_the_bridge_sends_becomes_its_dropped_notice() {
    let (_dir, folder) = folder();
    let mut log = LineLog::create(folder).unwrap();
    let longest = vec![b'x'; MAX_LINE_BYTES];
    log.append(&longest).unwrap();
    log.append(b"\n").unwrap();
    // One byte too long, in pieces; then one far longer, whose bytes are not all kept.
    log.append(&longest[..10]).unwrap();
    log.append(&longest).unwrap();
    log.append(b"y\nshort\n").unwrap();
    for _ in 0..5 {
        log.append(&longest).unwrap();
    }
    let added = log.append(b"\n").unwrap();
    assert_eq!(added.from, 4);
    assert_eq!(
        added.bytes,
        b"{\"type\": \"dropped\", \"bytes\": 5242880}\n"
    );
    assert!(matches!(log.partial, Partial::Kept(ref start) if start.is_empty()));
    let page = all(&log, 0);
    let lines = lines_of(&page.lines.bytes);
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[0], &longest[..]);
    assert_eq!(lines[1], b"{\"type\": \"dropped\", \"bytes\": 1048587}");
    assert_eq!(lines[2], b"short");
}

#[test]
fn starts_empty_and_removes_everything_it_wrote() {
    let (_dir, folder) = folder();
    let mut log = LineLog::with_segment(folder.clone(), 64).unwrap();
    for _ in 0..10 {
        log.append(b"some line of output\n").unwrap();
    }
    assert!(folder.join(OLDER).exists());
    drop(log);
    let log = LineLog::create(folder.clone()).unwrap();
    assert_eq!((log.first(), log.next()), (1, 1));
    assert!(!folder.join(CURRENT).exists() && !folder.join(OLDER).exists());
    assert_eq!(all(&log, 0).lines.count, 0);
    log.remove().unwrap();
    assert!(!folder.exists());

    // A folder that holds something else stays, without the log's files.
    let mut log = LineLog::create(folder.clone()).unwrap();
    log.append(b"line\n").unwrap();
    fs::write(folder.join("record.json"), b"{}").unwrap();
    log.remove().unwrap();
    assert!(folder.join("record.json").exists());
    assert!(!folder.join(CURRENT).exists());
}

#[cfg(unix)]
#[test]
fn only_the_owner_reads_the_files() {
    use std::os::unix::fs::PermissionsExt;
    let (_dir, folder) = folder();
    let mut log = LineLog::with_segment(folder.clone(), 64).unwrap();
    for _ in 0..4 {
        log.append(b"a secret shown on screen\n").unwrap();
    }
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&folder), 0o700);
    assert_eq!(mode(&folder.join(CURRENT)), 0o600);
    assert_eq!(mode(&folder.join(OLDER)), 0o600);
}

#[cfg(unix)]
#[test]
fn never_writes_through_a_link() {
    let (dir, folder) = folder();
    let mut log = LineLog::create(folder.clone()).unwrap();
    let elsewhere = dir.path().join("elsewhere");
    fs::write(&elsewhere, b"").unwrap();
    std::os::unix::fs::symlink(&elsewhere, folder.join(CURRENT)).unwrap();
    assert!(log.append(b"line\n").is_err());
    assert_eq!(fs::read(&elsewhere).unwrap(), b"");
    assert_eq!(log.next(), 1, "a line that was not written gets no number");
}
