//! Updating a small Windows-like installation in place.

use std::fs;
use std::path::{Path, PathBuf};

use super::*;
use crate::create;

const TAG: &str = "18a2b3c4d5e6f708";

fn header() -> Header {
    Header {
        platform: "windows-x64".into(),
        from: "0.1.0".into(),
        to: "0.2.0".into(),
    }
}

fn bytes(seed: u32, length: usize) -> Vec<u8> {
    let mut state = seed;
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .collect()
}

fn put(root: &Path, path: &str, contents: &[u8]) {
    let file = join(root, path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, contents).unwrap();
}

struct Install {
    _dir: tempfile::TempDir,
    /// The installed folder, updated in place.
    installed: PathBuf,
    /// A pristine copy of the old version.
    old: PathBuf,
    new: PathBuf,
    patch: PathBuf,
}

const LAST: [&str; 4] = [
    "claude-manager.exe",
    "cm-daemon.exe",
    "runtime-release.json",
    "runtime-release.sig",
];

/// Two versions: programs patched, a kept browser, a new and a removed file, a new folder.
fn install() -> Install {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("old");
    let new = dir.path().join("new");
    let installed = dir.path().join("Claude Manager");
    let program = bytes(1, 300_000);
    let mut changed = program.clone();
    changed[7000..7300].copy_from_slice(&bytes(2, 300));
    for root in [&old, &new] {
        put(root, "browser/chrome.exe", &bytes(3, 200_000));
        put(root, "installer/vc_redist.x64.exe", &bytes(4, 50_000));
        put(root, "cm.exe", b"cm kept");
    }
    for (root, version) in [(&old, "0.1.0"), (&new, "0.2.0")] {
        put(
            root,
            "runtime-release.json",
            format!("{{\"v\":\"{version}\"}}").as_bytes(),
        );
        put(root, "runtime-release.sig", version.as_bytes());
    }
    put(&old, "claude-manager.exe", &program);
    put(&new, "claude-manager.exe", &changed);
    put(&old, "cm-daemon.exe", &bytes(5, 100_000));
    put(&new, "cm-daemon.exe", &bytes(6, 100_000));
    put(&old, "linux/gone.bin", b"only in the old version");
    put(&new, "linux/desktop/cm-desktop-display", &bytes(7, 40_000));
    copy_tree(&old, &installed);
    // Records of the setup program, in neither version.
    put(&installed, "Uninstall.exe", b"uninstaller");
    put(&installed, "installer/update-status.txt", b"result=running");
    let patch = dir.path().join("update.cmpatch");
    create(&old, &new, &header(), &patch).unwrap();
    Install {
        _dir: dir,
        installed,
        old,
        new,
        patch,
    }
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Every file below `root`, by `/` path, with its bytes.
fn files(root: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    let mut folders = vec![(root.to_path_buf(), String::new())];
    while let Some((folder, prefix)) = folders.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let entry = entry.unwrap();
            let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
            if entry.file_type().unwrap().is_dir() {
                folders.push((entry.path(), format!("{name}/")));
            } else {
                found.push((name, fs::read(entry.path()).unwrap()));
            }
        }
    }
    found.sort();
    found
}

fn without_records(mut found: Vec<(String, Vec<u8>)>) -> Vec<(String, Vec<u8>)> {
    found.retain(|(path, _)| path != "Uninstall.exe" && path != "installer/update-status.txt");
    found
}

impl Install {
    fn stage(&self) -> Result<Staged, PatchError> {
        stage(&self.patch, &self.installed, &header(), TAG)
    }

    fn swap(&self) -> Result<Swapped, SwapError> {
        let last: Vec<String> = LAST.iter().map(|path| (*path).to_owned()).collect();
        swap(&self.patch, &self.installed, &header(), TAG, &last)
    }
}

#[test]
fn the_patch_lists_what_the_new_version_lacks() {
    let install = install();
    let mut archive = open_patch(&install.patch).unwrap();
    let mut entries = archive.entries().unwrap();
    let plan = read_plan(&mut entries, &install.patch).unwrap();
    assert_eq!(plan.removed, ["linux/gone.bin"]);
}

#[test]
fn stage_then_swap_makes_the_new_version_and_keeps_the_records() {
    let install = install();
    let before = files(&install.installed);
    let staged = install.stage().unwrap();
    // cm.exe, the browser and the redistributable are kept; four files and a folder are new.
    assert_eq!(staged.kept, 3, "{staged:?}");
    assert_eq!(staged.written, 5, "{staged:?}");
    assert_eq!(staged.folders, 1, "{staged:?}");
    // Staged files sit beside the installed ones, which are untouched.
    let after_stage = files(&install.installed);
    for (path, contents) in &before {
        assert!(
            after_stage.contains(&(path.clone(), contents.clone())),
            "{path}"
        );
    }
    assert!(
        join(
            &install.installed,
            &format!("claude-manager.exe{STAGED}{TAG}")
        )
        .is_file()
    );
    let swapped = install.swap().unwrap();
    assert_eq!(swapped.replaced, 5, "{swapped:?}");
    assert_eq!(swapped.removed, 1, "{swapped:?}");
    assert!(swapped.at_restart.is_empty());
    assert_eq!(
        without_records(files(&install.installed)),
        files(&install.new)
    );
    assert_eq!(
        fs::read(install.installed.join("Uninstall.exe")).unwrap(),
        b"uninstaller"
    );
}

#[test]
fn a_changed_kept_file_stops_the_stage_and_writes_nothing() {
    let install = install();
    put(&install.installed, "browser/chrome.exe", b"edited");
    let before = files(&install.installed);
    let error = install.stage().unwrap_err();
    assert!(
        matches!(&error, PatchError::Verify { path, .. } if path == "browser/chrome.exe"),
        "{error}"
    );
    assert_eq!(files(&install.installed), before);
    assert!(!install.installed.join("linux/desktop").exists());
}

#[test]
fn a_patched_file_from_another_version_stops_the_stage_and_writes_nothing() {
    let install = install();
    let mut program = fs::read(install.installed.join("claude-manager.exe")).unwrap();
    program[10] ^= 0xff;
    fs::write(install.installed.join("claude-manager.exe"), &program).unwrap();
    let before = files(&install.installed);
    let error = install.stage().unwrap_err();
    assert!(
        matches!(&error, PatchError::Blob { .. } | PatchError::Verify { .. }),
        "{error}"
    );
    assert_eq!(files(&install.installed), before);
    assert!(!install.installed.join("linux/desktop").exists());
    fs::remove_file(install.installed.join("claude-manager.exe")).unwrap();
    assert!(matches!(install.stage(), Err(PatchError::Missing(_))));
}

#[test]
fn only_its_own_versions_and_a_tag_apply() {
    let install = install();
    let before = files(&install.installed);
    let mut other = header();
    other.from = "0.1.1".into();
    assert!(matches!(
        stage(&install.patch, &install.installed, &other, TAG),
        Err(PatchError::Mismatch { .. })
    ));
    for tag in ["", "ABC", "../x", "a.b", &"a".repeat(33)] {
        assert!(
            matches!(
                stage(&install.patch, &install.installed, &header(), tag),
                Err(PatchError::Malformed(_))
            ),
            "{tag:?}"
        );
    }
    assert_eq!(files(&install.installed), before);
}

#[test]
fn a_swap_needs_its_staged_files_whole() {
    let install = install();
    install.stage().unwrap();
    let staged = join(&install.installed, &format!("cm-daemon.exe{STAGED}{TAG}"));
    fs::write(&staged, b"tampered").unwrap();
    let before = files(&install.installed);
    let error = install.swap().unwrap_err();
    assert!(
        matches!(&error, SwapError::Restored(PatchError::Verify { .. })),
        "{error}"
    );
    assert_eq!(files(&install.installed), before);
}

#[test]
fn a_failed_swap_puts_every_file_back() {
    let install = install();
    install.stage().unwrap();
    // The last file named last cannot move aside: everything before it moved and goes back.
    let blocker = join(
        &install.installed,
        &format!("runtime-release.sig{OLD}{TAG}"),
    );
    fs::create_dir(&blocker).unwrap();
    fs::write(blocker.join("inside"), b"x").unwrap();
    let error = install.swap().unwrap_err();
    assert!(matches!(error, SwapError::Restored(_)), "{error}");
    fs::remove_dir_all(&blocker).unwrap();
    assert_eq!(
        without_records(files(&install.installed)),
        files(&install.old)
    );
}

#[test]
fn the_files_named_last_move_after_all_others() {
    let changed: Vec<String> = ["a.exe", "cm.exe", "lib/b.dll", "runtime-release.json"]
        .map(String::from)
        .to_vec();
    let removed = vec!["lib/gone.dll".to_owned()];
    let last: Vec<String> = ["runtime-release.json", "cm.exe", "unchanged.exe"]
        .map(String::from)
        .to_vec();
    assert_eq!(
        moves(&changed, &removed, &last),
        [
            Move::Replace("a.exe".into()),
            Move::Replace("lib/b.dll".into()),
            Move::Remove("lib/gone.dll".into()),
            Move::Replace("runtime-release.json".into()),
            Move::Replace("cm.exe".into()),
        ]
    );
}

#[test]
fn discard_removes_what_a_stage_wrote() {
    let install = install();
    install.stage().unwrap();
    assert_eq!(
        discard(&install.patch, &install.installed, &header(), TAG).unwrap(),
        5
    );
    let mut expected = files(&install.old);
    expected.sort();
    assert_eq!(without_records(files(&install.installed)), expected);
    assert_eq!(
        discard(&install.patch, &install.installed, &header(), TAG).unwrap(),
        0
    );
}

#[test]
fn a_stage_never_writes_over_a_staged_file() {
    let install = install();
    let staged = join(&install.installed, &format!("cm-daemon.exe{STAGED}{TAG}"));
    fs::write(&staged, b"someone else's").unwrap();
    assert!(matches!(install.stage(), Err(PatchError::Io { .. })));
    assert_eq!(fs::read(&staged).unwrap(), b"someone else's");
    assert!(!install.installed.join("linux/desktop").exists());
}

#[test]
fn a_folder_where_a_file_belongs_stops_the_stage() {
    let install = install();
    fs::remove_file(install.installed.join("cm.exe")).unwrap();
    fs::create_dir(install.installed.join("cm.exe")).unwrap();
    assert!(matches!(install.stage(), Err(PatchError::Unsupported(_))));
}

#[cfg(unix)]
#[test]
fn links_in_the_installation_are_never_followed() {
    let install = install();
    let outside = install.installed.parent().unwrap().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::rename(install.installed.join("linux"), outside.join("linux")).unwrap();
    std::os::unix::fs::symlink(outside.join("linux"), install.installed.join("linux")).unwrap();
    assert!(matches!(install.stage(), Err(PatchError::Unsupported(_))));
    assert!(!outside.join("linux/desktop").exists());
}

#[test]
fn names_windows_would_read_otherwise_are_refused() {
    let install = install();
    let dir = install.installed.parent().unwrap();
    let new = dir.join("odd");
    copy_tree(&install.new, &new);
    put(&new, "browser/aux.dll", b"device");
    let patch = dir.join("odd.cmpatch");
    create(&install.old, &new, &header(), &patch).unwrap();
    assert!(matches!(
        stage(&patch, &install.installed, &header(), TAG),
        Err(PatchError::Unsupported(path)) if path == "browser/aux.dll"
    ));
}
