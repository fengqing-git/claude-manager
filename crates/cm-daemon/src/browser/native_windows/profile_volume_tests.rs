use std::ffi::OsStr;
use std::fs;
use std::process::Command;

use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SetNamedSecurityInfoW,
};
use windows_sys::Win32::Security::{
    GetSecurityDescriptorDacl, PROTECTED_DACL_SECURITY_INFORMATION,
};

use super::super::super::profile_check::{NETWORK_SANDBOX, Report, Rule, check};
use super::*;

fn report(root: &Path) -> Report {
    let user = current_user().unwrap();
    let capabilities = capabilities();
    check(
        &Win32,
        root,
        &Accounts {
            user: &user,
            daemon: Some(&user),
            capabilities: &capabilities,
        },
    )
}

fn rule(root: &Path) -> Option<Rule> {
    report(root).finding.map(|finding| finding.rule)
}

/// A copy as the export makes it: a private folder, with files that take its access.
fn private_copy() -> (tempfile::TempDir, PathBuf) {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("browser");
    cm_platform::create_private_dir_new(&root).unwrap();
    fs::create_dir(root.join("Default")).unwrap();
    fs::write(root.join("Default").join("Preferences"), b"{}").unwrap();
    fs::write(root.join("Local State"), b"{}").unwrap();
    let root = cm_platform::without_verbatim_prefix(&fs::canonicalize(&root).unwrap());
    (parent, root)
}

fn set_dacl(path: &Path, sddl: &str) {
    let text: Vec<u16> = OsStr::new(sddl).encode_wide().chain(Some(0)).collect();
    let mut descriptor = null_mut();
    // SAFETY: the SDDL is NUL-terminated; descriptor receives a LocalAlloc allocation.
    let converted = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            text.as_ptr(),
            1,
            &mut descriptor,
            null_mut(),
        )
    };
    assert_ne!(converted, 0, "{sddl}");
    let descriptor = LocalAllocation(descriptor);
    let mut present = 0;
    let mut defaulted = 0;
    let mut acl = null_mut();
    // SAFETY: the descriptor is live and every output is writable.
    let found =
        unsafe { GetSecurityDescriptorDacl(descriptor.0, &mut present, &mut acl, &mut defaulted) };
    assert_ne!(found, 0);
    let name = wide(path);
    // SAFETY: name is NUL-terminated and acl belongs to the live descriptor.
    let status = unsafe {
        SetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            acl,
            null(),
        )
    };
    assert_eq!(status, 0, "{sddl}");
}

#[test]
fn a_private_copy_passes_as_the_core_sees_it() {
    let (_parent, root) = private_copy();
    let report = report(&root);
    assert_eq!(report.finding, None);
    assert_eq!(report.files, 2);
    assert_eq!(report.root_owner, Some(current_user().unwrap()));
}

#[test]
fn writers_the_core_refuses_are_named_and_its_network_sandbox_is_not() {
    let (_parent, root) = private_copy();
    let me = current_user().unwrap();
    let file = root.join("Default").join("Preferences");
    set_dacl(
        &file,
        &format!("D:P(A;;FA;;;{me})(A;;0x1301bf;;;{NETWORK_SANDBOX})"),
    );
    assert_eq!(rule(&root), None);
    set_dacl(&file, &format!("D:P(A;;FA;;;{me})(A;;0x1301bf;;;WD)"));
    assert_eq!(
        rule(&root),
        Some(Rule::ForeignWriteAce {
            sid_kind: "well_known:everyone".into(),
            mask: 0x0013_01bf,
        })
    );
    set_dacl(&file, &format!("D:P(A;;FA;;;{me})(A;;FR;;;WD)(D;;FA;;;BG)"));
    assert_eq!(rule(&root), None);
    set_dacl(
        &file,
        &format!("D:P(A;;FA;;;{me})(XA;;FR;;;WD;(Member_of {{SID(BA)}}))"),
    );
    assert_eq!(rule(&root), Some(Rule::AceType { ace_type: 9 }));
}

#[test]
fn links_inside_the_copy_fail() {
    let (_parent, root) = private_copy();
    fs::hard_link(
        root.join("Local State"),
        root.join("Default").join("Linked State"),
    )
    .unwrap();
    assert_eq!(rule(&root), Some(Rule::HardLink { links: 2 }));

    let (_parent, root) = private_copy();
    let target = root.join("Default");
    let junction = root.join("Junction");
    let output = cm_platform::std_child_output(
        Command::new(cm_platform::command_prompt().unwrap())
            .args(["/d", "/c", "mklink", "/J"])
            .arg(&junction)
            .arg(&target),
    )
    .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(rule(&root), Some(Rule::ReparseEntry));
    fs::remove_dir(&junction).unwrap();
}

#[test]
fn paths_the_core_cannot_open_fail_where_rust_could() {
    let (_parent, root) = private_copy();
    let used = root.as_os_str().encode_wide().count() + r"\Default\".len();
    let name = "d".repeat(260 - used);
    fs::write(root.join("Default").join(&name), b"deep").unwrap();
    assert_eq!(rule(&root), Some(Rule::LongPath { length: 260 }));
    fs::remove_file(root.join("Default").join(&name)).unwrap();
    fs::write(root.join("Default").join(&name[1..]), b"deep").unwrap();
    assert_eq!(rule(&root), None);

    let verbatim = PathBuf::from(format!(r"\\?\{}", root.display()));
    assert_eq!(rule(&verbatim), Some(Rule::PathForm));
}
