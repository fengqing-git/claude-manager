//! Claude Manager's own folders inside a shared folder: absent to the guest, and out of reach
//! for anything that would create, remove or rename them.
#![cfg(target_os = "macos")]

#[path = "fs_support/mod.rs"]
mod support;

use std::fs;
use std::path::PathBuf;

use support::{Fs, ROOT, TempFolder, linux, names, open};

const SIZE: u32 = 1 << 16;

/// A home-like folder with the app's data in `Library/App` and its commands in `.local/bin`.
fn home() -> TempFolder {
    let folder = TempFolder::new();
    fs::create_dir_all(folder.join("Library/App/instances")).expect("mkdir");
    fs::write(folder.join("Library/App/state.db"), b"secret").expect("write");
    fs::create_dir_all(folder.join("Library/Other")).expect("mkdir");
    fs::create_dir_all(folder.join(".local/bin")).expect("mkdir");
    fs::write(folder.join(".local/bin/claude1"), b"#!/bin/sh").expect("write");
    fs::write(folder.join("notes"), b"x").expect("write");
    folder
}

fn listing(fs: &Fs, node: u64) -> Vec<String> {
    let fh = fs.open_dir(node).expect("OPENDIR");
    let entries = fs.read_dir(node, fh, 0, SIZE).expect("READDIR");
    let plus = fs.read_dir_plus(node, fh, 0, SIZE).expect("READDIRPLUS");
    fs.release_dir(node, fh).expect("RELEASEDIR");
    let mut found: Vec<String> = names(&entries).into_iter().map(str::to_owned).collect();
    let mut found_plus: Vec<String> = names(&plus).into_iter().map(str::to_owned).collect();
    found.sort();
    found_plus.sort();
    assert_eq!(found, found_plus, "READDIR and READDIRPLUS agree");
    found
}

fn shared_home(hidden: Vec<PathBuf>) -> (Fs, TempFolder, u64) {
    let folder = home();
    let hidden = hidden
        .into_iter()
        .map(|relative| folder.path.join(relative))
        .collect();
    let fs = Fs::with_hidden(hidden);
    fs.share(&[("s", &folder.path, false)]);
    let root = fs.lookup(ROOT, "s").expect("share root").node;
    (fs, folder, root)
}

#[test]
fn hidden_folders_look_absent_inside_a_shared_folder() {
    let (fs, _folder, root) = shared_home(vec!["Library/App".into(), ".local/bin".into()]);
    let library = fs.lookup(root, "Library").expect("LOOKUP Library").node;
    let local = fs.lookup(root, ".local").expect("LOOKUP .local").node;
    for name in ["App", "APP", "app"] {
        assert_eq!(
            fs.lookup(library, name).map(drop),
            Err(linux::ENOENT),
            "{name}"
        );
    }
    assert_eq!(fs.lookup(local, "bin").map(drop), Err(linux::ENOENT));
    assert!(fs.lookup(library, "Other").is_ok());
    assert!(fs.lookup(root, "notes").is_ok());

    assert_eq!(listing(&fs, library), [".", "..", "Other"]);
    assert_eq!(listing(&fs, local), [".", ".."]);
    assert_eq!(
        listing(&fs, root),
        [".", "..", ".local", "Library", "notes"]
    );
}

#[test]
fn hidden_folders_cannot_be_made_removed_or_renamed() {
    let (fs, folder, root) = shared_home(vec!["Library/App".into(), ".local/bin".into()]);
    let library = fs.lookup(root, "Library").expect("LOOKUP").node;
    let local = fs.lookup(root, ".local").expect("LOOKUP").node;
    let notes = fs.lookup(root, "notes").expect("LOOKUP").node;

    assert_eq!(
        fs.mkdir(library, "App", 0o755, 0).map(drop),
        Err(linux::EACCES)
    );
    assert_eq!(fs.create(library, "app").map(drop), Err(linux::EACCES));
    assert_eq!(
        fs.mknod(local, "bin", 0o644, 0).map(drop),
        Err(linux::EACCES)
    );
    assert_eq!(
        fs.symlink(library, "App", "/tmp").map(drop),
        Err(linux::EACCES)
    );
    assert_eq!(fs.link(notes, local, "bin").map(drop), Err(linux::EACCES));
    assert_eq!(fs.rmdir(local, "bin"), Err(linux::EACCES));
    assert_eq!(fs.unlink(library, "App"), Err(linux::EACCES));
    assert_eq!(
        fs.rename(library, "App", library, "Taken"),
        Err(linux::EACCES)
    );
    assert_eq!(
        fs.rename(library, "Other", library, "App"),
        Err(linux::EACCES)
    );
    assert_eq!(
        fs.rename2(library, "Other", local, "bin", 2),
        Err(linux::EACCES)
    );

    assert_eq!(
        fs::read(folder.join("Library/App/state.db")).expect("host"),
        b"secret"
    );
    assert!(folder.join(".local/bin/claude1").exists());
    assert!(folder.join("Library/Other").is_dir());
    assert!(!folder.join("Library/Taken").exists());
}

#[test]
fn a_hidden_folder_made_later_is_hidden_by_its_path() {
    let folder = TempFolder::new();
    fs::create_dir(folder.join(".local")).expect("mkdir");
    let fs = Fs::with_hidden(vec![folder.join(".local/bin")]);
    fs.share(&[("s", &folder.path, false)]);
    let root = fs.lookup(ROOT, "s").expect("share root").node;
    let local = fs.lookup(root, ".local").expect("LOOKUP").node;

    assert_eq!(
        fs.mkdir(local, "bin", 0o755, 0).map(drop),
        Err(linux::EACCES)
    );
    assert!(!folder.join(".local/bin").exists());

    fs::create_dir(folder.join(".local/bin")).expect("host mkdir");
    assert_eq!(fs.lookup(local, "bin").map(drop), Err(linux::ENOENT));
    assert_eq!(listing(&fs, local), [".", ".."]);
}

#[test]
fn a_hidden_folder_reached_by_another_spelling_is_hidden_by_identity() {
    let folder = home();
    // The same folder by a path outside the share, as a firmlink like /System/Volumes/Data
    // would give it.
    let elsewhere = TempFolder::new();
    std::os::unix::fs::symlink(folder.join("Library"), elsewhere.join("lib")).expect("symlink");
    let fs = Fs::with_hidden(vec![elsewhere.join("lib/App")]);
    fs.share(&[("s", &folder.path, false)]);
    let root = fs.lookup(ROOT, "s").expect("share root").node;
    let library = fs.lookup(root, "Library").expect("LOOKUP").node;

    assert_eq!(fs.lookup(library, "App").map(drop), Err(linux::ENOENT));
    assert_eq!(listing(&fs, library), [".", "..", "Other"]);
    assert_eq!(fs.rmdir(library, "App"), Err(linux::EACCES));
}

#[test]
fn a_share_inside_a_hidden_folder_works_as_usual() {
    let folder = home();
    let fs = Fs::with_hidden(vec![folder.join("Library/App")]);
    let inner = folder.join("Library/App/instances");
    fs.share(&[("own", &inner, false)]);
    let root = fs.lookup(ROOT, "own").expect("share root").node;
    let (file, fh) = fs.create(root, "log").expect("CREATE");
    fs.write(file.node, fh, 0, b"ok").expect("WRITE");
    fs.release(file.node, fh).expect("RELEASE");
    assert_eq!(listing(&fs, root), [".", "..", "log"]);
    assert_eq!(fs::read(inner.join("log")).expect("host"), b"ok");
}

#[test]
fn files_outside_hidden_folders_stay_usable() {
    let (fs, folder, root) = shared_home(vec!["Library/App".into()]);
    let library = fs.lookup(root, "Library").expect("LOOKUP").node;
    let other = fs.lookup(library, "Other").expect("LOOKUP").node;
    let (file, fh) = fs.create(other, "new").expect("CREATE");
    fs.write(file.node, fh, 0, b"data").expect("WRITE");
    fs.release(file.node, fh).expect("RELEASE");
    fs.rename(other, "new", library, "Moved").expect("RENAME");
    let moved = fs.lookup(library, "Moved").expect("LOOKUP").node;
    let fh = fs.open(moved, open::RDONLY).expect("OPEN");
    assert_eq!(fs.read(moved, fh, 0, 10).expect("READ"), b"data");
    fs.release(moved, fh).expect("RELEASE");
    assert!(folder.join("Library/Moved").exists());
}

#[test]
fn folders_on_the_way_to_a_hidden_one_stay_in_place() {
    let (fs, folder, root) = shared_home(vec!["Library/App".into(), ".local/bin".into()]);
    let library = fs.lookup(root, "Library").expect("LOOKUP").node;
    fs.mkdir(root, "Elsewhere", 0o755, 0).expect("MKDIR");

    assert_eq!(fs.rename(root, "Library", root, "Lib2"), Err(linux::EACCES));
    assert_eq!(
        fs.rename(root, "Elsewhere", root, ".local"),
        Err(linux::EACCES)
    );
    assert_eq!(fs.rename(root, "Library", library, "x"), Err(linux::EACCES));
    assert!(folder.join("Library/App/state.db").exists());
    assert!(folder.join("Elsewhere").is_dir());
    // Still a normal folder otherwise.
    assert!(fs.mkdir(library, "Notes", 0o755, 0).is_ok());
    assert!(fs.rename(library, "Notes", root, "Moved notes").is_ok());
}

#[test]
fn nothing_but_a_folder_may_take_the_name_of_one_on_the_way() {
    let folder = TempFolder::new();
    let fs = Fs::with_hidden(vec![folder.join(".local/bin")]);
    fs.share(&[("s", &folder.path, false)]);
    let root = fs.lookup(ROOT, "s").expect("share root").node;

    assert_eq!(
        fs.symlink(root, ".local", "/tmp").map(drop),
        Err(linux::EACCES)
    );
    assert_eq!(fs.create(root, ".LOCAL").map(drop), Err(linux::EACCES));
    let local = fs.mkdir(root, ".local", 0o755, 0).expect("MKDIR").node;
    assert_eq!(
        fs.symlink(local, "bin", "/tmp").map(drop),
        Err(linux::EACCES)
    );
    assert!(folder.join(".local").is_dir());
    assert!(!folder.join(".local/bin").exists());
}

#[test]
fn a_hidden_folder_moved_on_the_host_stays_hidden() {
    let (fs, folder, root) = shared_home(vec!["Library/App".into()]);
    fs::rename(folder.join("Library/App"), folder.join("Library/Moved")).expect("host rename");
    // The next change of the shared folders reads the identities again.
    fs.share(&[("s", &folder.path, false)]);
    let library = fs.lookup(root, "Library").expect("LOOKUP").node;
    assert_eq!(fs.lookup(library, "Moved").map(drop), Err(linux::ENOENT));
    assert_eq!(listing(&fs, library), [".", "..", "Other"]);
}
