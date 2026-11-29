//! What a new terminal window runs for a command name on Windows: the folders of `PATH` as
//! Windows builds it for newly started programs, searched with the extensions of `PATHEXT`.
//! Nothing is started; PowerShell and Command Prompt search the same way.
#![allow(unsafe_code)]

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::FileTypeExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use thiserror::Error;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, REG_EXPAND_SZ,
};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

use crate::bounded::CommandError;
use crate::path_list;
use crate::shortcut::registry::{self, Key};

const MAX_NAMES: usize = 300;
const MACHINE_ENVIRONMENT: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
const USER_ENVIRONMENT: &str = "Environment";
const SHELLS: [&str; 3] = ["powershell.exe", "pwsh.exe", "cmd.exe"];

/// The terminals Claude Manager knows how to ask about commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellKind {
    /// PowerShell or Command Prompt, which find commands the same way.
    Windows,
}

impl ShellKind {
    /// Recognizes `powershell.exe`, `pwsh.exe`, and `cmd.exe` by the file name of the program.
    pub fn of(program: &Path) -> Option<Self> {
        let name = program.file_name()?.to_str()?;
        SHELLS
            .iter()
            .any(|shell| name.eq_ignore_ascii_case(shell))
            .then_some(Self::Windows)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Windows => "Windows",
        }
    }
}

/// Windows PowerShell, which every Windows has and which new terminal windows start.
pub fn login_shell() -> Option<PathBuf> {
    let mut buffer = vec![0u16; 260];
    for _ in 0..2 {
        // SAFETY: buffer has buffer.len() writable units.
        let len = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
        if len == 0 {
            return None;
        }
        if len < buffer.len() {
            let system = PathBuf::from(OsString::from_wide(&buffer[..len]));
            return Some(system.join(r"WindowsPowerShell\v1.0\powershell.exe"));
        }
        // Too small: `len` is the size needed, terminating NUL included.
        buffer.resize(len.min(32768), 0);
    }
    None
}

/// One thing a command name can run, in the order it is looked up. Windows finds only files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellEntry {
    Alias { definition: String },
    Function { file: Option<String> },
    Builtin,
    Keyword,
    File { path: String },
}

/// What a new terminal window sees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellReport {
    pub kind: ShellKind,
    /// The machine's `PATH` followed by the user's, variables expanded (empty entries dropped).
    pub path: Vec<String>,
    /// Always `None` on Windows.
    pub config_dir: Option<String>,
    /// Every asked name mapped to what it can run, first match first (empty = not found).
    pub commands: BTreeMap<String, Vec<ShellEntry>>,
}

#[derive(Debug, Error)]
pub enum ProbeError {
    #[error("{} is not a supported shell", .0.display())]
    Unsupported(PathBuf),
    #[error("{0:?} is not a command name that can be asked about")]
    InvalidName(String),
    #[error("could not run the shell")]
    Run(#[source] CommandError),
    #[error("the shell's answer was incomplete")]
    Incomplete,
}

/// Finds what each of `names` (at most 300 plain command names) runs in a new terminal
/// window of `shell`, from the `PATH` and `PATHEXT` that Windows gives new programs. No
/// program is started, so `timeout` does not apply.
pub fn probe(
    shell: &Path,
    _home: &Path,
    names: &[&str],
    _timeout: Duration,
) -> Result<ShellReport, ProbeError> {
    let kind = ShellKind::of(shell).ok_or_else(|| ProbeError::Unsupported(shell.to_owned()))?;
    if let Some(&invalid) = names
        .get(MAX_NAMES)
        .or_else(|| names.iter().find(|name| !path_list::is_command_name(name)))
    {
        return Err(ProbeError::InvalidName(invalid.to_owned()));
    }
    let environment = |root, key, value| {
        variable(root, key, value).map_err(|error| {
            tracing::debug!(%error, value, "could not read the environment from the registry");
            ProbeError::Incomplete
        })
    };
    let machine_path = environment(HKEY_LOCAL_MACHINE, MACHINE_ENVIRONMENT, "Path")?;
    let user_path = environment(HKEY_CURRENT_USER, USER_ENVIRONMENT, "Path")?;
    let extensions = environment(HKEY_LOCAL_MACHINE, MACHINE_ENVIRONMENT, "PATHEXT")?;
    let path: Vec<String> = [machine_path, user_path]
        .iter()
        .flatten()
        .flat_map(|value| path_list::search_dirs(value))
        .map(str::to_owned)
        .collect();
    let extensions = path_list::extensions(extensions.as_deref());
    let commands = names
        .iter()
        .map(|&name| {
            let found = path_list::find_command(&path, &extensions, name, is_present)
                .into_iter()
                .map(|path| ShellEntry::File { path })
                .collect();
            (name.to_owned(), found)
        })
        .collect();
    Ok(ShellReport {
        kind,
        path,
        config_dir: None,
        commands,
    })
}

/// The text of an environment variable as Windows hands it to new programs, or `None` when it
/// is not set there.
fn variable(root: HKEY, key: &str, value: &str) -> io::Result<Option<String>> {
    let key = match Key::open(root, key, KEY_QUERY_VALUE) {
        Ok(key) => key,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    match key.value(value)? {
        Some(value) if value.kind == REG_EXPAND_SZ => {
            registry::expand(&value.lossy_text()).map(Some)
        }
        Some(value) if value.is_text() => Ok(Some(value.lossy_text())),
        _ => Ok(None),
    }
}

/// Whether a file a command search would try is there. Programs behind reparse points, such
/// as the Microsoft Store's app aliases, count too.
fn is_present(candidate: &str) -> bool {
    let candidate = Path::new(candidate);
    candidate.is_absolute()
        && fs::symlink_metadata(candidate).is_ok_and(|metadata| {
            let kind = metadata.file_type();
            !kind.is_dir() && !kind.is_symlink_dir()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_windows_terminals_by_program_name() {
        let cases = [
            (
                r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
                Some(ShellKind::Windows),
            ),
            (
                r"C:\Program Files\PowerShell\7\pwsh.exe",
                Some(ShellKind::Windows),
            ),
            (r"C:\Windows\System32\CMD.EXE", Some(ShellKind::Windows)),
            ("pwsh.exe", Some(ShellKind::Windows)),
            (r"C:\Program Files\Git\bin\bash.exe", None),
            (r"C:\tools\pwsh", None),
            ("", None),
        ];
        for (program, expected) in cases {
            assert_eq!(ShellKind::of(Path::new(program)), expected, "{program:?}");
        }
        assert_eq!(ShellKind::Windows.name(), "Windows");
    }

    #[test]
    fn the_login_shell_is_windows_powershell() {
        let shell = login_shell().unwrap();
        assert!(shell.is_absolute());
        assert_eq!(ShellKind::of(&shell), Some(ShellKind::Windows));
    }

    #[test]
    fn refuses_unsupported_shells_and_odd_names() {
        let timeout = Duration::from_secs(5);
        let home = Path::new(r"C:\nonexistent");
        let error = probe(Path::new(r"C:\bash.exe"), home, &["cm"], timeout).unwrap_err();
        assert!(matches!(error, ProbeError::Unsupported(_)), "{error:?}");
        for name in ["a b", "$(x)", "", "a.b", r"..\x"] {
            let error = probe(Path::new("cmd.exe"), home, &["cm", name], timeout).unwrap_err();
            assert!(
                matches!(&error, ProbeError::InvalidName(invalid) if invalid == name),
                "{error:?}"
            );
        }
    }

    #[test]
    fn reports_the_path_a_new_terminal_gets() {
        let shell = login_shell().unwrap();
        let names = ["cmd", "claude-manager-surely-missing"];
        let report = probe(&shell, Path::new(r"C:\"), &names, Duration::ZERO).unwrap();
        assert_eq!(report.kind, ShellKind::Windows);
        assert!(!report.path.is_empty());
        assert!(matches!(
            report.commands["cmd"].first(),
            Some(ShellEntry::File { path }) if path.to_ascii_lowercase().ends_with(r"\cmd.exe")
        ));
        assert!(report.commands["claude-manager-surely-missing"].is_empty());
    }
}
