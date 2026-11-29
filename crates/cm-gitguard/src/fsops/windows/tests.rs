use super::*;

fn root() -> (tempfile::TempDir, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().canonicalize().unwrap();
    (temp, path)
}
#[test]
fn writes_are_no_replace_or_atomic_and_leave_no_temporary_handles() {
    let (_temp, root) = root();
    let path = root.join("config");
    assert!(place(&path, b"first", 0o644).unwrap());
    assert!(!place(&path, b"second", 0o644).unwrap());
    assert_eq!(std::fs::read(&path).unwrap(), b"first");
    replace(&path, b"third", 0o644).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"third");
    assert!(matches!(take(&path, 100).unwrap(), Contents::File { bytes, .. } if bytes == b"third"));
    assert_eq!(read(&path, 100).unwrap(), Contents::Missing);
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
}
#[test]
fn replaces_under_a_pinned_parent_whatever_the_spelling_of_its_path() {
    let (_temp, root) = root();
    let plain = PathBuf::from(
        root.to_str()
            .unwrap()
            .strip_prefix("\\\\?\\")
            .unwrap_or(root.to_str().unwrap()),
    );
    for folder in [root.clone(), plain] {
        let path = folder.join("record.json");
        replace(&path, b"first", 0o600).unwrap();
        replace(&path, b"second", 0o600).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"second");
        // A read-only target is replaced too: rewritten files keep their permission bits.
        replace(&path, b"read-only", 0o444).unwrap();
        replace(&path, b"third", 0o600).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"third");
        std::fs::remove_file(&path).unwrap();
    }
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
}
#[test]
fn pinned_parent_cannot_be_swapped_during_operation() {
    let (_temp, root) = root();
    std::fs::create_dir(root.join("inside")).unwrap();
    let parent = Parent::open(&root.join("inside/config")).unwrap();
    assert!(std::fs::rename(root.join("inside"), root.join("moved")).is_err());
    drop(parent);
    std::fs::rename(root.join("inside"), root.join("moved")).unwrap();
}
#[test]
fn directories_are_not_taken_and_devices_or_alternate_streams_are_rejected() {
    let (_temp, root) = root();
    std::fs::create_dir(root.join("directory")).unwrap();
    assert!(matches!(
        take(&root.join("directory"), 100).unwrap(),
        Contents::Other(_)
    ));
    for name in ["NUL", "config:hidden", "COM1.txt", "trailing."] {
        assert!(place(&root.join(name), b"bad", 0o644).is_err());
    }
    assert!(root.join("directory").is_dir());
}
#[test]
fn junctions_are_read_without_traversal_and_round_trip() {
    let (_temp, root) = root();
    let destination = root.join("outside");
    std::fs::create_dir(&destination).unwrap();
    std::fs::write(destination.join("secret"), b"unchanged").unwrap();
    // Path::strip_prefix compares components, so the verbatim prefix is removed as text.
    let text = destination.to_str().unwrap();
    let print = text.strip_prefix("\\\\?\\").unwrap_or(text);
    let native = format!("\\??\\{print}");
    let utf16 =
        |value: &str| -> Vec<u8> { value.encode_utf16().flat_map(u16::to_le_bytes).collect() };
    let (substitute, print) = (utf16(&native), utf16(print));
    // The layout `mklink /J` writes: both names NUL-terminated, which NTFS requires.
    let names = [substitute.as_slice(), &[0, 0], &print, &[0, 0]].concat();
    let mut raw = vec![0u8; 16];
    raw[..4].copy_from_slice(&super::super::reparse::JUNCTION.to_le_bytes());
    raw[4..6].copy_from_slice(&((8 + names.len()) as u16).to_le_bytes());
    raw[10..12].copy_from_slice(&(substitute.len() as u16).to_le_bytes());
    raw[12..14].copy_from_slice(&((substitute.len() + 2) as u16).to_le_bytes());
    raw[14..16].copy_from_slice(&(print.len() as u16).to_le_bytes());
    raw.extend(names);
    let target = super::super::reparse::encode(&raw, true).unwrap();
    let link = root.join("link");
    assert!(place_link(&link, &target).unwrap());
    assert!(
        matches!(read(&link, 0).unwrap(), Contents::Link { target: actual, .. } if actual == target)
    );
    assert!(read(&link.join("secret"), 100).is_err());
    assert!(replace(&link.join("secret"), b"bad", 0o644).is_err());
    assert!(matches!(take(&link, 0).unwrap(), Contents::Link { .. }));
    assert!(place_link(&link, &target).unwrap());
    assert_eq!(
        std::fs::read(destination.join("secret")).unwrap(),
        b"unchanged"
    );
    take(&link, 0).unwrap();
}
