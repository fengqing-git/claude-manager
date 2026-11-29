use super::open;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW};

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

fn moved(source: &Path, target: &Path) -> io::Result<()> {
    let (source, target) = (wide(source), wide(target));
    // SAFETY: both paths are NUL-terminated and outlive the call.
    if unsafe { MoveFileExW(source.as_ptr(), target.as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[test]
fn programs_can_move_files_into_a_pinned_folder() {
    let root = tempfile::tempdir().unwrap();
    let pinned = root.path().join("pinned");
    std::fs::create_dir(&pinned).unwrap();
    let outside = root.path().join("outside.txt");
    std::fs::write(&outside, b"x").unwrap();
    let folder = root.path().join("outside-folder");
    std::fs::create_dir(&folder).unwrap();
    let _pin = open(&pinned, true).unwrap();

    moved(&outside, &pinned.join("inside.txt")).unwrap();
    moved(&pinned.join("inside.txt"), &pinned.join("renamed.txt")).unwrap();
    moved(&folder, &pinned.join("folder")).unwrap();
    assert!(pinned.join("renamed.txt").is_file());
    assert!(pinned.join("folder").is_dir());
}

#[test]
fn a_pinned_folder_and_its_parent_cannot_be_moved_or_removed() {
    let root = tempfile::tempdir().unwrap();
    let parent = root.path().join("parent");
    let pinned = parent.join("pinned");
    std::fs::create_dir_all(&pinned).unwrap();
    let pin = open(&pinned, true).unwrap();

    assert!(moved(&pinned, &parent.join("swapped")).is_err());
    assert!(moved(&parent, &root.path().join("swapped")).is_err());
    assert!(std::fs::remove_dir(&pinned).is_err());
    assert!(pinned.is_dir());

    drop(pin);
    moved(&pinned, &parent.join("swapped")).unwrap();
}

#[test]
fn a_pinned_file_still_refuses_writers_moves_and_removal() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("installed.bin");
    std::fs::write(&file, b"x").unwrap();
    let _pin = open(&file, false).unwrap();

    assert!(std::fs::OpenOptions::new().write(true).open(&file).is_err());
    assert!(moved(&file, &root.path().join("swapped.bin")).is_err());
    assert!(std::fs::remove_file(&file).is_err());
}
