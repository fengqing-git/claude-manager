//! Spawning and querying the `cm-vmhelper` program.

use std::fs::OpenOptions;
use std::os::fd::OwnedFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use cm_platform::spawn_child;
use cm_vmhelper::protocol::PROTOCOL_VERSION;
use tokio::net::UnixStream;
use tokio::process::{Child, Command};

use crate::error::VmError;

const VERSION_TIMEOUT: Duration = Duration::from_secs(20);

/// The helper needs nothing from our environment; a cleared one keeps the daemon's variables
/// (and anything a user put there) out of it.
///
/// Never killed on drop: SIGKILL would leave QEMU running, whereas the closed control socket
/// makes the helper stop QEMU first.
fn helper_command(helper: &Path) -> Command {
    let mut command = Command::new(helper);
    command.env_clear();
    command
}

/// Starts the helper with one end of a fresh socket pair as its stdin (the control channel) and
/// stderr appended to `log`.
pub(crate) fn spawn(helper: &Path, log: &Path) -> Result<(UnixStream, Child), VmError> {
    let (daemon_end, helper_end) = std::os::unix::net::UnixStream::pair()
        .map_err(VmError::io("creating the control socket"))?;
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(log)
        .map_err(VmError::io("opening the helper log"))?;
    let mut command = helper_command(helper);
    command
        .arg("--control-fd")
        .arg("0")
        .stdin(Stdio::from(OwnedFd::from(helper_end)))
        .stdout(Stdio::null())
        .stderr(Stdio::from(log));
    let child = spawn_child(&mut command).map_err(VmError::io("starting the VM helper"))?;
    daemon_end
        .set_nonblocking(true)
        .map_err(VmError::io("configuring the control socket"))?;
    let stream =
        UnixStream::from_std(daemon_end).map_err(VmError::io("registering the control socket"))?;
    Ok((stream, child))
}

/// A helper that died cannot stop its QEMU, so another copy of the program looks for it. The
/// same check runs when the account next starts; this just does not wait for that.
pub(crate) async fn stop_orphan(helper: &Path, lock: &str, qemu: &str) {
    let mut command = helper_command(helper);
    command
        .kill_on_drop(true)
        .args(["--stop-orphan", lock, qemu])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let Ok(mut child) = spawn_child(&mut command) else {
        tracing::warn!("cannot look for a QEMU left behind");
        return;
    };
    if tokio::time::timeout(VERSION_TIMEOUT, child.wait())
        .await
        .is_err()
    {
        tracing::warn!("looking for a QEMU left behind took too long");
    }
}

/// Confirms the helper can run at all and speaks our protocol, without starting a VM.
pub(crate) async fn check_version(helper: &Path) -> Result<(), VmError> {
    let mut command = helper_command(helper);
    command
        .kill_on_drop(true)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let child = spawn_child(&mut command).map_err(VmError::io("running the VM helper"))?;
    let output = tokio::time::timeout(VERSION_TIMEOUT, child.wait_with_output())
        .await
        .map_err(|_| VmError::Timeout {
            operation: "version",
            timeout: VERSION_TIMEOUT,
        })?
        .map_err(VmError::io("running the VM helper"))?;
    let found = std::str::from_utf8(&output.stdout)
        .ok()
        .and_then(|text| text.trim().parse::<u32>().ok())
        .ok_or_else(|| VmError::Protocol("the helper reported no protocol version".into()))?;
    if found != PROTOCOL_VERSION {
        return Err(VmError::ProtocolMismatch {
            expected: PROTOCOL_VERSION,
            found,
        });
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    use nix::fcntl::{FcntlArg, fcntl};

    use super::*;

    fn fake_helper(directory: &Path, script: &str) -> PathBuf {
        let helper = directory.join("fake-helper");
        std::fs::write(&helper, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
        helper
    }

    /// A descriptor received from another VM's helper is inheritable until FD_CLOEXEC is set;
    /// a helper started in that moment must still not get it.
    #[tokio::test]
    async fn the_helper_gets_no_descriptor_beyond_its_own() {
        let directory = tempfile::tempdir().unwrap();
        let (_reader, writer) = std::io::pipe().unwrap();
        let inheritable = fcntl(&writer, FcntlArg::F_DUPFD(300)).unwrap();
        let helper = fake_helper(
            directory.path(),
            &format!("[ -e /dev/fd/{inheritable} ] && echo inherited >&2; echo started >&2"),
        );
        let log = directory.path().join("helper.log");
        let (_control, mut child) = spawn(&helper, &log).unwrap();
        assert!(child.wait().await.unwrap().success());
        nix::unistd::close(inheritable).unwrap();
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "started\n");
    }

    #[tokio::test]
    async fn the_helper_starts_with_an_empty_environment() {
        let directory = tempfile::tempdir().unwrap();
        let helper = fake_helper(directory.path(), "/usr/bin/env >&2");
        let log = directory.path().join("helper.log");
        let (_control, mut child) = spawn(&helper, &log).unwrap();
        assert!(child.wait().await.unwrap().success());
        let environment = std::fs::read_to_string(&log).unwrap();
        // `cargo test` runs us with HOME, PATH and CARGO_* set.
        for inherited in ["HOME=", "PATH=", "CARGO"] {
            assert!(
                !environment.lines().any(|line| line.starts_with(inherited)),
                "{inherited} reached the helper:\n{environment}"
            );
        }
    }

    #[tokio::test]
    async fn a_helper_with_another_protocol_is_refused() {
        let directory = tempfile::tempdir().unwrap();
        let good = fake_helper(directory.path(), &format!("echo {PROTOCOL_VERSION}"));
        check_version(&good).await.unwrap();
        let bad = fake_helper(directory.path(), "echo 2");
        assert!(matches!(
            check_version(&bad).await,
            Err(VmError::ProtocolMismatch { found: 2, .. })
        ));
    }
}
