#![allow(unsafe_code)]

use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::path::{Component, PathBuf, Prefix};
use std::ptr::null_mut;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE,
};
use windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows_sys::Win32::UI::Shell::{FOLDERID_Profile, FOLDERID_ProgramData, SHGetKnownFolderPath};
use windows_sys::core::GUID;

use crate::shortcut::registry::{Key, Value};

const PROFILE_LIST: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList";
const SYSTEM_DRIVE: &str = "%SystemDrive%";

pub fn user_home_dir() -> io::Result<PathBuf> {
    if let Some(home) =
        crate::env_override(crate::EnvOverride::UserHome).filter(|home| !home.is_empty())
    {
        let home = PathBuf::from(home);
        if !home.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "CM_USER_HOME must be absolute",
            ));
        }
        return Ok(home);
    }
    known_folder(&FOLDERID_Profile)
}

/// The folder for data all users share (`C:\ProgramData`), asked of Windows rather than read
/// from the environment.
pub fn program_data_dir() -> io::Result<PathBuf> {
    // Windows records the folder as `%SystemDrive%\ProgramData` and fills the drive in from
    // this process's environment, which a daemon started with few variables does not have.
    known_folder(&FOLDERID_ProgramData).or_else(|_| recorded_program_data())
}

/// The folder as the registry records it, with the drive Windows is installed on filled in.
fn recorded_program_data() -> io::Result<PathBuf> {
    let recorded = Key::open(HKEY_LOCAL_MACHINE, PROFILE_LIST, KEY_QUERY_VALUE)?
        .value("ProgramData")?
        .filter(Value::is_text)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "Windows records no ProgramData folder",
            )
        })?
        .text()?;
    with_system_drive(&recorded, &system_drive()?)
}

/// The SID of everyone with a profile on this computer: whoever has signed in, and Windows's own
/// accounts. A profile that would not load is listed with `.bak` after the SID.
pub(crate) fn profiles() -> io::Result<Vec<String>> {
    Key::open(HKEY_LOCAL_MACHINE, PROFILE_LIST, KEY_ENUMERATE_SUB_KEYS)?.subkeys()
}

/// `recorded` with a leading `%SystemDrive%` replaced by `drive`. Any other variable, or a
/// folder that is not absolute, is an error.
fn with_system_drive(recorded: &str, drive: &str) -> io::Result<PathBuf> {
    let starts_with_drive = recorded
        .get(..SYSTEM_DRIVE.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(SYSTEM_DRIVE));
    let folder = if starts_with_drive {
        format!("{drive}{}", &recorded[SYSTEM_DRIVE.len()..])
    } else {
        recorded.to_owned()
    };
    let path = PathBuf::from(&folder);
    if folder.contains('%') || !path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the recorded ProgramData folder cannot be resolved",
        ));
    }
    Ok(path)
}

/// The drive Windows is installed on, such as `C:`, asked of Windows rather than read from the
/// environment.
pub fn system_drive() -> io::Result<String> {
    let mut buffer = [0u16; 260];
    // SAFETY: buffer provides the advertised writable UTF-16 units.
    let length =
        unsafe { GetSystemWindowsDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if length == 0 {
        return Err(io::Error::last_os_error());
    }
    let no_drive = || io::Error::other("the Windows directory has no drive letter");
    let directory = PathBuf::from(OsString::from_wide(
        buffer.get(..length).ok_or_else(no_drive)?,
    ));
    match directory.components().next() {
        Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_)) => prefix
            .as_os_str()
            .to_str()
            .map(str::to_owned)
            .ok_or_else(no_drive),
        _ => Err(no_drive()),
    }
}

fn known_folder(id: &GUID) -> io::Result<PathBuf> {
    let mut path = null_mut();
    // SAFETY: path is writable; the null token asks on behalf of the current user.
    let result = unsafe { SHGetKnownFolderPath(id, 0, null_mut(), &mut path) };
    if result < 0 {
        return Err(io::Error::from_raw_os_error(result));
    }
    let mut len = 0;
    // SAFETY: SHGetKnownFolderPath returns a NUL-terminated allocation.
    while len < 32768 && unsafe { *path.add(len) } != 0 {
        len += 1;
    }
    let result = if len == 32768 {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "known folder path is too long",
        ))
    } else {
        // SAFETY: the bounded scan above found this allocation's terminator.
        Ok(PathBuf::from(OsString::from_wide(unsafe {
            std::slice::from_raw_parts(path, len)
        })))
    };
    // SAFETY: this is the allocation returned by SHGetKnownFolderPath.
    unsafe { CoTaskMemFree(path.cast()) };
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::process::{Command, Stdio};

    /// What the daemon keeps of the environment it is started from.
    const KEPT: [&str; 9] = [
        "APPDATA",
        "LOCALAPPDATA",
        "PATH",
        "PATHEXT",
        "SYSTEMROOT",
        "TEMP",
        "TMP",
        "USERPROFILE",
        "WINDIR",
    ];

    #[test]
    fn fills_in_the_system_drive() {
        assert_eq!(
            with_system_drive(r"%SystemDrive%\ProgramData", "C:").unwrap(),
            PathBuf::from(r"C:\ProgramData")
        );
        assert_eq!(
            with_system_drive(r"%SYSTEMDRIVE%\Shared", "D:").unwrap(),
            PathBuf::from(r"D:\Shared")
        );
        assert_eq!(
            with_system_drive(r"E:\ProgramData", "C:").unwrap(),
            PathBuf::from(r"E:\ProgramData")
        );
        for unresolved in [
            r"%ProgramFiles%\Data",
            r"%SystemDrive%\%USERNAME%",
            "%SystemDrive%",
            r"\ProgramData",
            "",
        ] {
            assert!(with_system_drive(unresolved, "C:").is_err(), "{unresolved}");
        }
    }

    #[test]
    fn the_system_drive_is_a_drive_letter() {
        let drive = system_drive().unwrap();
        assert_eq!(drive.len(), 2);
        assert!(drive.ends_with(':'));
    }

    #[test]
    fn the_recorded_folder_is_the_known_one() {
        // Windows itself finds the folder only with `SystemDrive` in the environment.
        if let Ok(known) = known_folder(&FOLDERID_ProgramData) {
            assert_eq!(recorded_program_data().unwrap(), known);
        }
    }

    /// A copy of this test program with only the daemon's variables, running `helper`.
    #[allow(clippy::disallowed_methods)] // A plain child whose whole environment is chosen here.
    fn with_the_daemons_variables(helper: &str) -> std::process::Output {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", helper, "--ignored", "--nocapture"])
            .env_clear()
            .env("FEW_VARIABLES_TEST", "1")
            .stdin(Stdio::null());
        for name in KEPT {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        command.output().unwrap()
    }

    fn reported<'a>(output: &'a str, key: &str) -> &'a str {
        output
            .lines()
            .find_map(|line| line.strip_prefix(key))
            .unwrap_or_else(|| panic!("the helper did not report {key}: {output}"))
    }

    #[test]
    fn finds_program_data_with_the_daemons_few_variables() {
        let output = with_the_daemons_variables("home::tests::program_data_helper");
        let printed = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{printed}");
        assert_eq!(
            Path::new(reported(&printed, "PROGRAM_DATA=")),
            program_data_dir().unwrap()
        );
    }

    #[test]
    #[ignore = "helper process used by finds_program_data_with_the_daemons_few_variables"]
    fn program_data_helper() {
        if std::env::var_os("FEW_VARIABLES_TEST").is_none() {
            return;
        }
        assert!(std::env::var_os("SystemDrive").is_none());
        assert!(std::env::var_os("ProgramData").is_none());
        println!(
            "KNOWN_FOLDER_OK={}",
            known_folder(&FOLDERID_ProgramData).is_ok()
        );
        println!("PROGRAM_DATA={}", program_data_dir().unwrap().display());
    }

    #[test]
    fn the_systems_ssh_runs_with_the_daemons_few_variables_and_program_data() {
        let output = with_the_daemons_variables("home::tests::ssh_helper");
        let printed = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{printed}");
        if reported(&printed, "SSH=") == "missing" {
            return;
        }
        assert_eq!(reported(&printed, "SSH_WITH_PROGRAM_DATA="), "exit code: 0");
    }

    #[tokio::test]
    #[ignore = "helper process used by the_systems_ssh_runs_with_the_daemons_few_variables_and_program_data"]
    async fn ssh_helper() {
        if std::env::var_os("FEW_VARIABLES_TEST").is_none() {
            return;
        }
        let ssh = crate::command_prompt()
            .unwrap()
            .with_file_name("OpenSSH")
            .join("ssh.exe");
        if !ssh.is_file() {
            println!("SSH=missing");
            return;
        }
        println!("SSH={}", ssh.display());
        for program_data in [None, Some(program_data_dir().unwrap())] {
            let mut command = tokio::process::Command::new(&ssh);
            command
                .arg("-V")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let key = if let Some(folder) = &program_data {
                command.env("ProgramData", folder);
                "SSH_WITH_PROGRAM_DATA"
            } else {
                "SSH_WITHOUT_PROGRAM_DATA"
            };
            let output = crate::spawn_child(&mut command)
                .unwrap()
                .wait_with_output()
                .await
                .unwrap();
            println!("{key}={}", output.status);
        }
    }
}
