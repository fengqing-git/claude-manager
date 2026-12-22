//! Facts about this Mac that decide whether accounts can run on it: free space, hardware
//! virtualization, and disk encryption.
#![allow(unsafe_code)]

use std::ffi::{CStr, CString, OsString};
use std::io;
use std::mem::{self, MaybeUninit};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr;
use std::time::Duration;

use crate::bounded::{CommandError, run_bounded};
use crate::hypervisor::HypervisorStatus;

const DISKUTIL: &str = "/usr/sbin/diskutil";
const SYSTEM_PROFILER: &str = "/usr/sbin/system_profiler";
/// `system_profiler` takes well under a second; anything slower is not the answer we want.
const HOST_HARDWARE_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_HARDWARE_OUTPUT: usize = 64 * 1024;
/// `diskutil info -plist` prints about 5 KiB.
const MAX_DISKUTIL_OUTPUT: usize = 256 * 1024;

/// The volume holding a path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeInfo {
    /// Where the volume is mounted, such as `/System/Volumes/Data` (statfs `f_mntonname`).
    pub mount_point: PathBuf,
    /// Bytes available to unprivileged users (`f_bavail * f_bsize`, saturating).
    pub available_bytes: u64,
}

/// The volume holding `path`, from `statfs`. Errors are the OS error, such as `NotFound`.
pub fn volume_info(path: &Path) -> io::Result<VolumeInfo> {
    let path = CString::new(path.as_os_str().as_bytes())?;
    let mut stats = MaybeUninit::<libc::statfs>::zeroed();
    // SAFETY: `path` is NUL-terminated and `stats` is valid for writing one `statfs` record.
    if unsafe { libc::statfs(path.as_ptr(), stats.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the record started zeroed and statfs filled it in; every bit pattern is valid.
    let stats = unsafe { stats.assume_init() };
    let mount_point: Vec<u8> = stats
        .f_mntonname
        .iter()
        .take_while(|&&byte| byte != 0)
        .map(|&byte| byte as u8)
        .collect();
    Ok(VolumeInfo {
        mount_point: PathBuf::from(OsString::from_vec(mount_point)),
        available_bytes: stats.f_bavail.saturating_mul(u64::from(stats.f_bsize)),
    })
}

/// Whether this Mac supports the Hypervisor framework (`kern.hv_support`). Macs without the
/// setting do not.
pub fn is_hypervisor_supported() -> io::Result<bool> {
    Ok(sysctl_int(c"kern.hv_support")? == Some(1))
}

/// [`is_hypervisor_supported`] as a status. A Mac has nothing to turn on, so one without
/// support is `NotRunning`.
pub fn hypervisor_status() -> HypervisorStatus {
    match is_hypervisor_supported() {
        Ok(true) => HypervisorStatus::Ready,
        Ok(false) => HypervisorStatus::NotRunning,
        Err(error) => HypervisorStatus::Unknown(error),
    }
}

/// An integer sysctl, or `None` when this Mac does not have it.
fn sysctl_int(name: &CStr) -> io::Result<Option<libc::c_int>> {
    let mut value: libc::c_int = 0;
    let mut len = mem::size_of::<libc::c_int>();
    // SAFETY: `name` is NUL-terminated, `value` is valid for writes of `len` bytes, and no new
    // value is passed.
    let result = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            (&raw mut value).cast(),
            &mut len,
            ptr::null_mut(),
            0,
        )
    };
    if result != 0 {
        let error = io::Error::last_os_error();
        return match error.raw_os_error() {
            Some(libc::ENOENT) => Ok(None),
            _ => Err(error),
        };
    }
    if len != mem::size_of::<libc::c_int>() {
        let message = format!("sysctl {name:?} is not an integer");
        return Err(io::Error::other(message));
    }
    Ok(Some(value))
}

/// This Mac's own hardware, as the system describes it. Blocking: `system_profiler` answers
/// in about a tenth of a second, and only account creation asks for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostHardware {
    /// The marketing name, such as `MacBook Pro`.
    pub model_name: String,
    /// The model identifier, such as `Mac17,8`.
    pub model_id: String,
    /// The chip, such as `Apple M5 Pro`.
    pub chip: String,
    /// The firmware version the Mac reports, such as `20457.41.3`.
    pub firmware: String,
}

/// Reads [`HostHardware`]; `Ok(None)` when the system does not describe itself the usual way.
pub fn host_hardware() -> Result<Option<HostHardware>, CommandError> {
    let mut command = Command::new(SYSTEM_PROFILER);
    command.args(["SPHardwareDataType"]);
    let output = run_bounded(command, HOST_HARDWARE_TIMEOUT, MAX_HARDWARE_OUTPUT)?;
    if !output.status.success() {
        return Ok(None);
    }
    Ok(parse_host_hardware(&String::from_utf8_lossy(
        &output.stdout,
    )))
}

/// Picks the `Key: value` lines `system_profiler` prints under "Hardware Overview".
fn parse_host_hardware(text: &str) -> Option<HostHardware> {
    let field = |name: &str| {
        text.lines().find_map(|line| {
            let (key, value) = line.trim().split_once(':')?;
            (key == name).then(|| value.trim().to_owned())
        })
    };
    let model_name = field("Model Name")?;
    let model_id = field("Model Identifier")?;
    let chip = field("Chip")?;
    let firmware = field("System Firmware Version").unwrap_or_else(|| "1.0".to_owned());
    let all_present = [&model_name, &model_id, &chip, &firmware]
        .iter()
        .all(|value| !value.is_empty() && value.len() <= 64);
    all_present.then_some(HostHardware {
        model_name,
        model_id,
        chip,
        firmware,
    })
}

/// Whether FileVault protects the volume mounted at `mount_point`, according to
/// `diskutil info -plist`. `Ok(None)` when diskutil does not say: no `FileVault` key, an
/// `Error` plist, unparsable output, or a non-zero exit. A relative `mount_point` gives
/// `Ok(None)` without running diskutil, which would read it as an option or a disk name.
/// Blocking.
pub fn filevault_status(
    mount_point: &Path,
    timeout: Duration,
) -> Result<Option<bool>, CommandError> {
    Ok(diskutil_info(mount_point, timeout)?.and_then(|plist| parse_filevault(&plist)))
}

/// What `diskutil info -plist` prints about a volume, given its mount point or its device; `None`
/// as for [`filevault_status`]. Blocking.
pub(crate) fn diskutil_info(
    volume: &Path,
    timeout: Duration,
) -> Result<Option<Vec<u8>>, CommandError> {
    if !volume.is_absolute() {
        return Ok(None);
    }
    let mut command = Command::new(DISKUTIL);
    command.args(["info", "-plist"]).arg(volume);
    let output = run_bounded(command, timeout, MAX_DISKUTIL_OUTPUT)?;
    Ok(output.status.success().then_some(output.stdout))
}

fn parse_filevault(plist: &[u8]) -> Option<bool> {
    diskutil_flag(plist, "FileVault")
}

/// The yes or no called `name` in the top-level dictionary of `diskutil info -plist` output.
pub(crate) fn diskutil_flag(plist: &[u8], name: &str) -> Option<bool> {
    let mut rest = std::str::from_utf8(plist).ok()?;
    // Containers open at this point; 1 means directly inside the top-level dictionary.
    let mut depth = 0usize;
    while let Some((tag, after)) = next_tag(rest) {
        rest = after;
        match tag {
            "dict" | "array" if depth > 0 => depth += 1,
            "dict" => depth = 1,
            "/dict" | "/array" if depth > 1 => depth -= 1,
            // The top-level dictionary ended without the key, or there is none.
            "array" | "/dict" | "/array" => return None,
            "key" if depth == 1 => {
                let (key, after) = rest.split_once("</key>")?;
                rest = after;
                if key == name {
                    let value = rest.trim_start();
                    return if value.starts_with("<true/>") {
                        Some(true)
                    } else if value.starts_with("<false/>") {
                        Some(false)
                    } else {
                        None
                    };
                }
            }
            _ => {}
        }
    }
    None
}

/// The inside of the next `<…>` tag, and the text after it.
fn next_tag(text: &str) -> Option<(&str, &str)> {
    let start = text.find('<')?;
    text[start + 1..].split_once('>')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hardware_overview_is_read_the_way_system_profiler_prints_it() {
        let text = "Hardware:\n\n    Hardware Overview:\n\n      Model Name: MacBook Pro\n      Model Identifier: Mac17,8\n      Chip: Apple M5 Pro\n      Total Number of Cores: 18\n      Memory: 64 GB\n      System Firmware Version: 20457.41.3\n";
        let host = parse_host_hardware(text).expect("a complete overview");
        assert_eq!(host.model_name, "MacBook Pro");
        assert_eq!(host.model_id, "Mac17,8");
        assert_eq!(host.chip, "Apple M5 Pro");
        assert_eq!(host.firmware, "20457.41.3");

        assert!(parse_host_hardware("Hardware:\n").is_none());
        let without_firmware = "Model Name: Mac mini\nModel Identifier: Mac14,3\nChip: Apple M2\n";
        assert_eq!(
            parse_host_hardware(without_firmware).unwrap().firmware,
            "1.0"
        );
    }

    const TIMEOUT: Duration = Duration::from_secs(30);
    /// `diskutil info -plist /System/Volumes/Data` on a Mac with FileVault on, volume UUIDs
    /// replaced with zeros.
    const DATA_VOLUME: &[u8] = include_bytes!("../tests/fixtures/diskutil-info-data-volume.plist");
    /// `diskutil info -plist "/some/non mount/path"`.
    const NOT_A_MOUNT_POINT: &[u8] =
        include_bytes!("../tests/fixtures/diskutil-info-not-a-mount-point.plist");

    fn plist(entries: &str) -> String {
        format!("<plist version=\"1.0\">\n<dict>\n{entries}\n</dict>\n</plist>\n")
    }

    #[test]
    fn reads_filevault_from_diskutil_output() {
        assert_eq!(parse_filevault(DATA_VOLUME), Some(true));
        let off = plist("\t<key>FileVault</key>\n\t<false/>");
        assert_eq!(parse_filevault(off.as_bytes()), Some(false));
    }

    #[test]
    fn diskutil_errors_say_nothing_about_filevault() {
        assert_eq!(parse_filevault(NOT_A_MOUNT_POINT), None);
    }

    #[test]
    fn only_the_top_level_key_counts() {
        let nested = plist("<key>Inner</key><dict><key>FileVault</key><true/></dict>");
        assert_eq!(parse_filevault(nested.as_bytes()), None);
        let after_a_list = plist(
            "<key>Stores</key><array><dict><key>FileVault</key><true/></dict><dict/></array>\
             <key>FileVault</key><false/>",
        );
        assert_eq!(parse_filevault(after_a_list.as_bytes()), Some(false));
        let after_the_end = b"<plist><dict></dict><dict><key>FileVault</key><true/></dict></plist>";
        assert_eq!(parse_filevault(after_the_end), None);
        let in_a_top_level_list =
            b"<plist><array><dict><key>FileVault</key><true/></dict></array></plist>";
        assert_eq!(parse_filevault(in_a_top_level_list), None);
    }

    #[test]
    fn unreadable_output_says_nothing() {
        let outputs: [&[u8]; 6] = [
            b"",
            b"not a plist",
            b"\xff\xfe<plist><dict><key>FileVault</key><true/></dict></plist>",
            b"<plist><dict><key>FileVault",
            b"<plist><dict><key>FileVault</key>",
            b"<plist><dict><key>FileVault</key><string>yes</string></dict></plist>",
        ];
        for output in outputs {
            assert_eq!(parse_filevault(output), None, "{}", output.escape_ascii());
        }
    }

    #[test]
    fn describes_the_volume_holding_a_folder() {
        let dir = tempfile::TempDir::new().unwrap();
        let volume = volume_info(dir.path()).unwrap();
        assert!(volume.mount_point.is_absolute(), "{volume:?}");
        assert!(volume.available_bytes > 0, "{volume:?}");
    }

    #[test]
    fn reports_the_os_error_for_a_missing_path() {
        let dir = tempfile::TempDir::new().unwrap();
        let error = volume_info(&dir.path().join("missing")).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(libc::ENOENT));
    }

    #[test]
    fn reads_hypervisor_support() {
        let supported = is_hypervisor_supported().unwrap();
        assert_eq!(hypervisor_status().is_ready(), supported);
    }

    #[test]
    fn missing_settings_read_as_absent() {
        assert_eq!(sysctl_int(c"kern.no_such_setting").unwrap(), None);
        let cpus = sysctl_int(c"hw.ncpu").unwrap();
        assert!(cpus.is_some_and(|count| count > 0), "{cpus:?}");
    }

    #[test]
    fn reads_filevault_status_of_a_real_volume() {
        let dir = tempfile::TempDir::new().unwrap();
        let volume = volume_info(dir.path()).unwrap();
        // Whether FileVault is on depends on the Mac; only the query itself must work.
        filevault_status(&volume.mount_point, TIMEOUT).unwrap();
    }

    #[test]
    fn folders_that_are_not_mount_points_have_no_filevault_status() {
        let dir = tempfile::TempDir::new().unwrap();
        assert_eq!(filevault_status(dir.path(), TIMEOUT).unwrap(), None);
        let missing = Path::new("/some/non mount/path");
        assert_eq!(filevault_status(missing, TIMEOUT).unwrap(), None);
    }

    #[test]
    fn relative_paths_are_not_passed_to_diskutil() {
        // Running diskutil with no time at all would fail with `TimedOut`.
        assert_eq!(
            filevault_status(Path::new("-all"), Duration::ZERO).unwrap(),
            None
        );
    }
}
