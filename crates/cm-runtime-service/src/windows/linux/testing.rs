//! What the tests of accounts' files do to real folders.

use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

pub(super) const AUTHENTICATED_USERS: &str = "S-1-5-11";

pub(super) fn icacls(path: &Path, arguments: &[&str]) -> bool {
    Command::new("icacls")
        .arg(path)
        .args(arguments)
        .output()
        .unwrap()
        .status
        .success()
}

pub(super) fn allow(path: &Path, sid: &str, rights: &str) {
    assert!(icacls(path, &["/grant", &format!("*{sid}:{rights}")]));
}

/// Virus scanners may still hold what was just written.
pub(super) fn rename(from: &Path, to: &Path) {
    for _ in 0..30 {
        if std::fs::rename(from, to).is_ok() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    std::fs::rename(from, to).unwrap();
}

pub(super) fn junction(link: &Path, target: &Path) {
    let (link, target) = (link.display(), target.display());
    let status = Command::new("cmd")
        .raw_arg(format!(r#"/c mklink /J "{link}" "{target}""#))
        .status()
        .unwrap();
    assert!(status.success());
}
