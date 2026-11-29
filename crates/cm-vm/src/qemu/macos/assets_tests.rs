//! Where `MacAssets` finds QEMU and its files next to the helper.

use std::fs;
use std::path::Path;

use super::{FIRMWARE_NAME, LEGACY_QEMU_NAME, MacAssets, QEMU_NAME, VARIABLES_NAME};
use crate::error::VmError;

/// A development folder: the helper, the firmware and the Linux bridge, plus `programs`.
fn folder(programs: &[&str]) -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    let write = |relative: &str| {
        let path = root.path().join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, relative).unwrap();
    };
    write("cm-vmhelper");
    write(&format!("qemu/{FIRMWARE_NAME}"));
    write(&format!("qemu/{VARIABLES_NAME}"));
    write("linux-bridge/cm-guest-bridge");
    for program in programs {
        write(program);
    }
    root
}

fn qemu_found_in(root: &Path) -> Result<std::path::PathBuf, VmError> {
    MacAssets::around_helper(&root.join("cm-vmhelper")).map(|assets| assets.qemu)
}

#[test]
fn qemu_runs_under_a_name_process_lists_show_whole() {
    assert_eq!(QEMU_NAME, "cm-sandbox");
    assert!(QEMU_NAME.len() <= 16, "the kernel cuts process names at 16");
}

#[test]
fn the_renamed_program_wins_over_the_old_one() {
    let root = folder(&[QEMU_NAME, LEGACY_QEMU_NAME]);
    assert_eq!(
        qemu_found_in(root.path()).unwrap(),
        root.path().join(QEMU_NAME)
    );
}

#[test]
fn a_bundle_from_before_the_rename_still_runs() {
    let root = folder(&[LEGACY_QEMU_NAME]);
    assert_eq!(
        qemu_found_in(root.path()).unwrap(),
        root.path().join(LEGACY_QEMU_NAME)
    );
}

#[test]
fn a_missing_program_is_reported_under_its_new_name() {
    let root = folder(&[]);
    match qemu_found_in(root.path()) {
        Err(VmError::HelperNotFound { searched }) => {
            assert_eq!(searched, [root.path().join(QEMU_NAME)]);
        }
        other => panic!("expected HelperNotFound, got {other:?}"),
    }
}
