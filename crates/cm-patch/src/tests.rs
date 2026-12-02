//! Making and applying patches between two small bundles.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use super::*;

fn header() -> Header {
    Header {
        platform: "macos-arm64".into(),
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

fn write(path: &Path, contents: &[u8], mode: u32) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

struct Bundles {
    _dir: tempfile::TempDir,
    old: PathBuf,
    new: PathBuf,
    patch: PathBuf,
    staged: PathBuf,
}

/// Two versions of a bundle with every kind of change: kept, changed, added and removed files,
/// a changed mode, links kept, retargeted and added, and folders added and removed.
fn bundles() -> Bundles {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("old/App.app");
    let new = dir.path().join("new/App.app");
    let program = bytes(1, 400_000);
    let mut changed = program.clone();
    changed[5000..5200].copy_from_slice(&bytes(2, 200));
    for (root, version) in [(&old, "0.1.0"), (&new, "0.2.0")] {
        write(&root.join("Contents/Info.plist"), version.as_bytes(), 0o644);
        write(
            &root.join("Contents/Resources/kept.bin"),
            &bytes(3, 100_000),
            0o644,
        );
        fs::create_dir_all(root.join("Contents/Frameworks/X.framework/Versions/A")).unwrap();
        write(
            &root.join("Contents/Frameworks/X.framework/Versions/A/X"),
            b"framework",
            0o755,
        );
        symlink(
            "A",
            root.join("Contents/Frameworks/X.framework/Versions/Current"),
        )
        .unwrap();
    }
    write(&old.join("Contents/MacOS/app"), &program, 0o755);
    write(&new.join("Contents/MacOS/app"), &changed, 0o755);
    write(&old.join("Contents/MacOS/tool"), b"tool", 0o644);
    write(&new.join("Contents/MacOS/tool"), b"tool", 0o755);
    write(&old.join("Contents/Resources/gone.txt"), b"old only", 0o644);
    write(
        &old.join("Contents/Resources/Old/inside.txt"),
        b"old folder",
        0o644,
    );
    write(
        &new.join("Contents/Resources/New/added.bin"),
        &bytes(4, 50_000),
        0o644,
    );
    symlink("tool", old.join("Contents/MacOS/alias")).unwrap();
    symlink("app", new.join("Contents/MacOS/alias")).unwrap();
    symlink("../Resources/kept.bin", new.join("Contents/MacOS/kept")).unwrap();
    Bundles {
        patch: dir.path().join("update.cmpatch"),
        staged: dir.path().join("staged/App.app"),
        old,
        new,
        _dir: dir,
    }
}

impl Bundles {
    fn create(&self) -> Summary {
        fs::create_dir_all(self.staged.parent().unwrap()).unwrap();
        create(&self.old, &self.new, &header(), &self.patch).unwrap()
    }

    fn apply(&self) -> Result<Applied, PatchError> {
        apply(&self.patch, &self.old, &self.staged, &header())
    }
}

#[test]
fn a_patch_turns_the_old_bundle_into_the_new_one() {
    let bundles = bundles();
    let summary = bundles.create();
    // The tool keeps its bytes and only gains a mode.
    assert_eq!(summary.unchanged, 3, "{summary:?}");
    // Info.plist and the program are patched, one file is new.
    assert_eq!((summary.patched, summary.full), (2, 1), "{summary:?}");
    assert_eq!(summary.size, fs::metadata(&bundles.patch).unwrap().len());
    assert!(summary.size < 80_000, "{summary:?}");
    let applied = bundles.apply().unwrap();
    assert_eq!(applied.files, 6);
    assert_eq!((applied.copied, applied.decoded), (3, 3));
    compare(&bundles.staged, &bundles.new).unwrap();
    assert!(compare(&bundles.staged, &bundles.old).is_err());
    let tool = fs::metadata(bundles.staged.join("Contents/MacOS/tool")).unwrap();
    assert_eq!(tool.permissions().mode() & 0o777, 0o755);
    assert_eq!(
        fs::read_link(bundles.staged.join("Contents/MacOS/alias")).unwrap(),
        Path::new("app")
    );
    assert!(!bundles.staged.join("Contents/Resources/gone.txt").exists());
    assert!(!bundles.staged.join("Contents/Resources/Old").exists());
}

#[test]
fn the_same_bundles_make_the_same_bytes() {
    let bundles = bundles();
    bundles.create();
    let first = fs::read(&bundles.patch).unwrap();
    bundles.create();
    assert_eq!(fs::read(&bundles.patch).unwrap(), first);
}

#[test]
fn a_changed_installed_file_fails_the_check_and_leaves_nothing() {
    let bundles = bundles();
    bundles.create();
    fs::write(bundles.old.join("Contents/Resources/kept.bin"), b"edited").unwrap();
    let error = bundles.apply().unwrap_err();
    assert!(
        matches!(&error, PatchError::Verify { path, .. } if path == "Contents/Resources/kept.bin"),
        "{error}"
    );
    assert!(!bundles.staged.exists());
}

#[test]
fn a_patch_needs_the_file_it_was_made_against() {
    let bundles = bundles();
    bundles.create();
    let mut program = fs::read(bundles.old.join("Contents/MacOS/app")).unwrap();
    program[100] ^= 0xff;
    fs::write(bundles.old.join("Contents/MacOS/app"), &program).unwrap();
    let error = bundles.apply().unwrap_err();
    assert!(
        matches!(&error, PatchError::Blob { .. } | PatchError::Verify { .. }),
        "{error}"
    );
    assert!(!bundles.staged.exists());
    fs::remove_file(bundles.old.join("Contents/MacOS/app")).unwrap();
    symlink("tool", bundles.old.join("Contents/MacOS/app")).unwrap();
    assert!(matches!(bundles.apply(), Err(PatchError::Missing(_))));
}

#[test]
fn a_patch_applies_only_to_its_own_versions() {
    let bundles = bundles();
    bundles.create();
    fs::create_dir_all(bundles.staged.parent().unwrap()).unwrap();
    for change in [
        &|header: &mut Header| header.from = "0.1.1".into(),
        &|header: &mut Header| header.to = "0.3.0".into(),
        &|header: &mut Header| header.platform = "windows-x64".into(),
    ] as [&dyn Fn(&mut Header); 3]
    {
        let mut expected = header();
        change(&mut expected);
        let error = apply(&bundles.patch, &bundles.old, &bundles.staged, &expected).unwrap_err();
        assert!(matches!(error, PatchError::Mismatch { .. }), "{error}");
        assert!(!bundles.staged.exists());
    }
}

#[test]
fn refuses_to_build_over_something_already_there() {
    let bundles = bundles();
    bundles.create();
    fs::create_dir_all(&bundles.staged).unwrap();
    fs::write(bundles.staged.join("keep"), b"mine").unwrap();
    assert!(matches!(bundles.apply(), Err(PatchError::Io { .. })));
    assert_eq!(fs::read(bundles.staged.join("keep")).unwrap(), b"mine");
}

#[test]
fn refuses_a_tar_that_is_not_the_manifest_and_its_blobs() {
    let bundles = bundles();
    bundles.create();
    let original = fs::read(&bundles.patch).unwrap();
    let mut archive = tar::Archive::new(original.as_slice());
    let mut files: Vec<(String, Vec<u8>)> = archive
        .entries()
        .unwrap()
        .map(|entry| {
            let mut entry = entry.unwrap();
            let name = entry.path().unwrap().to_string_lossy().into_owned();
            let mut data = Vec::new();
            std::io::Read::read_to_end(&mut entry, &mut data).unwrap();
            (name, data)
        })
        .collect();
    assert_eq!(files[0].0, "manifest.json");
    let rebuild = |files: &[(String, Vec<u8>)]| {
        let mut builder = tar::Builder::new(Vec::new());
        for (name, data) in files {
            let mut header = tar::Header::new_ustar();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            builder
                .append_data(&mut header, name, data.as_slice())
                .unwrap();
        }
        fs::write(&bundles.patch, builder.into_inner().unwrap()).unwrap();
    };
    let mut extra = files.clone();
    extra.push(("blobs/9.zst".into(), b"x".to_vec()));
    rebuild(&extra);
    assert!(matches!(bundles.apply(), Err(PatchError::Malformed(_))));
    let mut swapped = files.clone();
    swapped.swap(1, 2);
    rebuild(&swapped);
    assert!(matches!(bundles.apply(), Err(PatchError::Malformed(_))));
    files.truncate(2);
    rebuild(&files);
    assert!(matches!(bundles.apply(), Err(PatchError::Malformed(_))));
    assert!(!bundles.staged.exists());
}

#[test]
fn refuses_a_manifest_naming_a_path_outside() {
    let bundles = bundles();
    bundles.create();
    let manifest = Manifest {
        v: FORMAT,
        platform: "macos-arm64".into(),
        from: "0.1.0".into(),
        to: "0.2.0".into(),
        entries: vec![Entry {
            path: "../escaped".into(),
            kind: Kind::Dir,
            mode: Some(0o755),
            size: None,
            sha256: None,
            target: None,
            source: None,
            blob: None,
        }],
        removed: Vec::new(),
    };
    let text = serde_json::to_vec(&manifest).unwrap();
    let mut builder = tar::Builder::new(Vec::new());
    let mut entry = tar::Header::new_ustar();
    entry.set_size(text.len() as u64);
    entry.set_mode(0o644);
    builder
        .append_data(&mut entry, "manifest.json", text.as_slice())
        .unwrap();
    fs::write(&bundles.patch, builder.into_inner().unwrap()).unwrap();
    assert!(matches!(
        bundles.apply(),
        Err(PatchError::Manifest(ManifestError::Path { .. }))
    ));
    assert!(!bundles.staged.parent().unwrap().join("escaped").exists());
}

#[test]
fn bundles_with_set_id_bits_or_odd_files_make_no_patch() {
    let bundles = bundles();
    fs::set_permissions(
        bundles.new.join("Contents/MacOS/tool"),
        fs::Permissions::from_mode(0o4755),
    )
    .unwrap();
    let error = create(&bundles.old, &bundles.new, &header(), &bundles.patch).unwrap_err();
    assert!(
        matches!(error, PatchError::Manifest(ManifestError::Field { .. })),
        "{error}"
    );
    assert!(!bundles.patch.exists());
}

#[test]
fn read_only_files_and_folders_apply() {
    let bundles = bundles();
    write(
        &bundles.new.join("Contents/Resources/Locked/readonly.txt"),
        b"read only",
        0o444,
    );
    fs::set_permissions(
        bundles.new.join("Contents/Resources/Locked"),
        fs::Permissions::from_mode(0o555),
    )
    .unwrap();
    fs::set_permissions(
        bundles.new.join("Contents/Resources/kept.bin"),
        fs::Permissions::from_mode(0o444),
    )
    .unwrap();
    bundles.create();
    bundles.apply().unwrap();
    compare(&bundles.staged, &bundles.new).unwrap();
    let locked = fs::metadata(bundles.staged.join("Contents/Resources/Locked")).unwrap();
    assert_eq!(locked.permissions().mode() & 0o777, 0o555);
    remove_all(bundles.staged.parent().unwrap()).unwrap();
    fs::set_permissions(
        bundles.new.join("Contents/Resources/Locked"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
}

#[cfg(target_os = "macos")]
#[test]
fn copies_lose_the_quarantine_of_a_downloaded_app() {
    let bundles = bundles();
    bundles.create();
    let kept = bundles.old.join("Contents/Resources/kept.bin");
    let quarantine = |path: &Path| {
        std::process::Command::new("/usr/bin/xattr")
            .args(["-p", "com.apple.quarantine"])
            .arg(path)
            .output()
            .unwrap()
            .status
            .success()
    };
    let added = std::process::Command::new("/usr/bin/xattr")
        .args(["-w", "com.apple.quarantine", "0081;6afc0489;Safari;"])
        .arg(&kept)
        .status()
        .unwrap();
    assert!(added.success());
    assert!(quarantine(&kept));
    // Read-only once applied: the attribute goes before the mode is set.
    fs::set_permissions(&kept, fs::Permissions::from_mode(0o444)).unwrap();
    let applied = bundles.apply().unwrap();
    assert!(applied.copied >= 1, "{applied:?}");
    assert!(!quarantine(
        &bundles.staged.join("Contents/Resources/kept.bin")
    ));
    assert!(quarantine(&kept));
}
