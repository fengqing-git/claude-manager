//! The Seatbelt profile QEMU runs in: no user files and no network. A guest that escapes into
//! QEMU gets only the descriptors it was handed.
#![allow(unsafe_code)]

use std::ffi::{CStr, CString, c_char};
use std::io;
use std::path::Path;

unsafe extern "C" {
    fn sandbox_init(profile: *const c_char, flags: u64, errorbuf: *mut *mut c_char) -> libc::c_int;
    fn sandbox_free_error(errorbuf: *mut c_char);
}

/// `qemu` must be canonical: Seatbelt compares the resolved path.
pub(crate) fn profile_for(
    qemu: &Path,
    chassis: Option<&crate::qemu::ChassisTable>,
) -> io::Result<CString> {
    profile(qemu, chassis.map(crate::qemu::ChassisTable::path))
}

fn profile(qemu: &Path, chassis: Option<&Path>) -> io::Result<CString> {
    let path = quoted(qemu)?;
    let chassis = chassis
        .map(|table| quoted(table).map(|path| format!("(allow file-read* (literal \"{path}\"))\n")))
        .transpose()?
        .unwrap_or_default();
    // QEMU resolves its own path while starting, and crashes when it cannot.
    let mut ancestors = String::new();
    for ancestor in qemu.ancestors().skip(1) {
        ancestors.push_str(&format!("  (literal \"{}\")\n", quoted(ancestor)?));
    }
    let profile = format!(
        r#"(version 1)
(deny default)
(import "dyld-support.sb")
(allow process-exec (literal "{path}"))
(allow signal (target self))
(allow sysctl-read)
(deny sysctl-read (sysctl-name-prefix "kern.proc"))
(deny process-info*)
(allow process-info* (target self))
(allow file-read* file-map-executable
  (literal "{path}")
  (subpath "/usr/lib")
  (subpath "/System/Library")
  (subpath "/Library/Apple/usr/lib"))
(allow file-read-metadata
{ancestors}  (subpath "/usr")
  (subpath "/System")
  (subpath "/private/var/db/dyld"))
(allow file-read* file-write-data
  (literal "/dev/null")
  (literal "/dev/urandom")
  (literal "/dev/random"))
(allow file-read* (subpath "/dev/fd"))
{chassis}
(allow ipc-posix-shm-read* ipc-posix-shm-write-create ipc-posix-shm-write-data ipc-posix-shm-write-unlink
  (ipc-posix-name-regex #"^/qemu"))
"#
    );
    CString::new(profile).map_err(io::Error::other)
}

fn quoted(path: &Path) -> io::Result<String> {
    Ok(path
        .to_str()
        .filter(|path| !path.chars().any(char::is_control))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid QEMU path"))?
        .replace('\\', "\\\\")
        .replace('"', "\\\""))
}

/// Applies `profile` to this process and everything it starts.
///
/// Called between fork and exec. The helper has started no other thread at that point, so the
/// allocations inside `sandbox_init` cannot deadlock.
pub(crate) fn apply(profile: &CStr) -> io::Result<()> {
    let mut error: *mut c_char = std::ptr::null_mut();
    // SAFETY: `profile` is NUL-terminated and `error` is valid for the out-pointer write.
    let result = unsafe { sandbox_init(profile.as_ptr(), 0, &raw mut error) };
    if result == 0 {
        return Ok(());
    }
    let message = if error.is_null() {
        "the sandbox was refused".to_owned()
    } else {
        // SAFETY: on failure `error` is a NUL-terminated string owned by the sandbox library.
        let text = unsafe { CStr::from_ptr(error) }
            .to_string_lossy()
            .into_owned();
        // SAFETY: `error` came from `sandbox_init` and is freed exactly once.
        unsafe { sandbox_free_error(error) };
        text
    };
    Err(io::Error::other(message))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::fs::File;
    use std::io::{Read, Seek, SeekFrom};

    use super::*;

    #[test]
    fn the_profile_denies_by_default_and_names_only_this_qemu() {
        let profile =
            profile_for(Path::new("/Applications/Claude Manager.app/qemu"), None).unwrap();
        let text = profile.to_str().unwrap();
        assert!(text.contains("(deny default)"));
        assert!(
            text.contains(
                r#"(allow process-exec (literal "/Applications/Claude Manager.app/qemu"))"#
            )
        );
        assert!(!text.contains("network"));
        assert!(!text.contains("/Users"));
    }

    /// Another process's command line and environment, as `ps eww` reads them.
    fn read_arguments_of(pid: libc::pid_t) -> bool {
        let mut name = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
        let mut buffer = vec![0u8; 1 << 20];
        let mut length = buffer.len();
        // SAFETY: both pointers are valid for the lengths given, and nothing is written back.
        let result = unsafe {
            libc::sysctl(
                name.as_mut_ptr(),
                name.len() as libc::c_uint,
                buffer.as_mut_ptr().cast(),
                &raw mut length,
                std::ptr::null_mut(),
                0,
            )
        };
        result == 0 && length > 0
    }

    /// The other half of the test below: this test binary again, sandboxed for good, which is
    /// why it must be its own process. Each check first succeeds, so a denial means something.
    #[test]
    #[ignore = "started by the_qemu_profile_keeps_its_promises"]
    fn sandboxed_probe() {
        let secret = std::env::var_os("SANDBOX_PROBE_SECRET").unwrap();
        let chassis = std::path::PathBuf::from(std::env::var_os("SANDBOX_PROBE_CHASSIS").unwrap());
        let expected = std::fs::read(&chassis).unwrap();
        let program = std::fs::canonicalize(std::env::current_exe().unwrap()).unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        // SAFETY: getppid takes nothing and cannot fail.
        let parent = unsafe { libc::getppid() };
        assert!(std::fs::read(&secret).is_ok());
        assert!(std::net::TcpStream::connect(address).is_ok());
        assert!(read_arguments_of(parent));

        apply(&profile(&program, Some(&chassis)).unwrap()).unwrap();

        assert_eq!(
            File::open(&chassis)
                .unwrap()
                .seek(SeekFrom::End(0))
                .unwrap(),
            expected.len() as u64
        );
        let mut table = Vec::new();
        File::open(&chassis)
            .unwrap()
            .read_to_end(&mut table)
            .unwrap();
        assert_eq!(
            table, expected,
            "the second QEMU loader open starts at byte zero"
        );
        assert!(
            std::fs::write(&chassis, b"changed").is_err(),
            "the table is read only"
        );

        assert!(std::fs::read(&secret).is_err(), "a user's file");
        assert!(std::fs::read_dir("/Users").is_err(), "listing folders");
        assert!(
            std::net::TcpStream::connect(address).is_err(),
            "the network"
        );
        assert!(!read_arguments_of(parent), "another process's arguments");
        #[allow(clippy::disallowed_methods)]
        let started = std::process::Command::new("/usr/bin/true").status();
        assert!(started.is_err(), "starting a program");
    }

    #[test]
    fn the_qemu_profile_keeps_its_promises() {
        let directory = tempfile::tempdir().unwrap();
        let secret = directory.path().join("secret");
        std::fs::write(&secret, "secret").unwrap();
        let chassis = directory.path().join("chassis.bin");
        std::fs::write(&chassis, b"SMBIOS\0\0").unwrap();
        let chassis = chassis.canonicalize().unwrap();
        #[allow(clippy::disallowed_methods)]
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "--ignored", "sandbox::tests::sandboxed_probe"])
            .env("SANDBOX_PROBE_SECRET", &secret)
            .env("SANDBOX_PROBE_CHASSIS", &chassis)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn paths_cannot_break_out_of_the_profile() {
        let profile = profile_for(Path::new(r#"/a"))(allow default)(x "#), None).unwrap();
        let text = profile.to_str().unwrap();
        assert!(!text.contains(r#"/a"))(allow default)"#));
        assert!(profile_for(Path::new("/a\nb"), None).is_err());
    }
}
