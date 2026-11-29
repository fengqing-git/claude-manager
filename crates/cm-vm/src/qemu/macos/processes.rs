//! The Mac processes that run one VM: the helper, which also serves the shared folders, and the
//! QEMU it started. Looked up the first time usage is asked for, then kept.

use std::ffi::OsStr;
use std::path::Path;

use cm_platform::ProcessIdentity;

pub(super) struct VmProcesses {
    helper_pid: u32,
    helper: Option<ProcessIdentity>,
    qemu: Option<ProcessIdentity>,
}

impl VmProcesses {
    pub(super) fn new(helper_pid: u32) -> Self {
        Self {
            helper_pid,
            helper: None,
            qemu: None,
        }
    }

    /// The helper and its QEMU, as far as they are found. The daemon has not reaped the helper,
    /// so its pid cannot belong to another program; readers still check each identity.
    pub(super) fn current(&mut self) -> Vec<ProcessIdentity> {
        if self.helper.is_none() {
            self.helper = ProcessIdentity::of(self.helper_pid).unwrap_or_else(|error| {
                tracing::debug!(%error, "cannot look up the VM helper");
                None
            });
        }
        if self.qemu.is_none()
            && let Some(helper) = &self.helper
        {
            self.qemu = match cm_platform::child_processes(helper.pid) {
                Ok(children) => children
                    .into_iter()
                    .find(|child| is_qemu(&child.executable)),
                Err(error) => {
                    tracing::debug!(%error, "cannot look up the VM's QEMU");
                    None
                }
            };
        }
        self.helper.iter().chain(&self.qemu).cloned().collect()
    }
}

/// QEMU runs as `cm-sandbox`; a VM a release before 0.1.39 started still runs under the old name
/// until it stops.
fn is_qemu(executable: &Path) -> bool {
    executable
        .file_name()
        .and_then(OsStr::to_str)
        .is_some_and(|name| name == super::QEMU_NAME || name == super::LEGACY_QEMU_NAME)
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    #[test]
    fn qemu_is_known_by_its_program_name() {
        assert!(is_qemu(Path::new(
            "/Applications/Claude Manager.app/Contents/MacOS/cm-sandbox"
        )));
        assert!(is_qemu(Path::new(
            "/Applications/Claude Manager.app/Contents/MacOS/qemu-system-aarch64"
        )));
        assert!(!is_qemu(Path::new("/usr/bin/qemu-img")));
        assert!(!is_qemu(Path::new("/usr/local/bin/qemu-system-x86_64")));
        assert!(!is_qemu(Path::new("/tmp/cm-sandbox/cm-vmhelper")));
        assert!(!is_qemu(Path::new("/tmp/qemu-system-aarch64/cm-vmhelper")));
    }

    #[test]
    fn finds_the_helper_and_keeps_it() {
        let mut processes = VmProcesses::new(std::process::id());
        let found = processes.current();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].pid, std::process::id());
        assert_eq!(processes.current(), found);
    }

    #[test]
    fn a_child_that_is_not_qemu_is_not_counted() {
        let mut child = cm_platform::spawn_std_child(Command::new("/bin/sleep").arg("30")).unwrap();
        let found = VmProcesses::new(std::process::id()).current();
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(!found.iter().any(|process| process.pid == child.id()));
    }

    #[test]
    fn a_helper_that_is_gone_has_no_processes() {
        let mut child = cm_platform::spawn_std_child(&mut Command::new("/usr/bin/true")).unwrap();
        let pid = child.id();
        child.wait().unwrap();
        assert!(VmProcesses::new(pid).current().is_empty());
    }
}
