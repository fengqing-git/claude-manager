//! The user's `PATH` variable, which gets the commands' folder only with the user's consent.
//! It stands in for the shell startup file of other systems: [`startup_file`] names it, the
//! "block" is the folder itself, and every other entry stays exactly as it was.
#![allow(unsafe_code)]

use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_EXPAND_SZ, REG_VALUE_TYPE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
};

use super::registry::{self, Key};
use crate::path_list::{self, MAX_VARIABLE_LEN};
use crate::shell::ShellKind;

/// How [`startup_file`] names the variable.
pub(crate) const USER_PATH_VARIABLE: &str = r"HKEY_CURRENT_USER\Environment\Path";
const ENVIRONMENT_KEY: &str = "Environment";
const PATH_VALUE: &str = "Path";
/// How long each window may take to take note of a changed environment.
const ANNOUNCE_TIMEOUT_MS: u32 = 5000;

#[derive(Debug, Error)]
pub enum ShellFileError {
    #[error("{} links to {}, outside the home folder", path.display(), target.display())]
    LinksOutsideHome { path: PathBuf, target: PathBuf },
    #[error("{} is not a text setting", path.display())]
    NotAFile { path: PathBuf },
    #[error("{} belongs to another user", path.display())]
    NotOwned { path: PathBuf },
    #[error("{} is longer than 32767 characters", path.display())]
    TooLarge { path: PathBuf },
    #[error("{} has other hard links", path.display())]
    HardLinked { path: PathBuf },
    #[error("could not read or write {}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

/// The user's `PATH` variable, whatever the terminal: new PowerShell and Command Prompt
/// windows alike build their `PATH` from it.
pub fn startup_file(_kind: ShellKind, _home: &Path, _config_dir: Option<&Path>) -> PathBuf {
    PathBuf::from(USER_PATH_VARIABLE)
}

/// Checks that the folder could be added to the variable without changing anything: it is
/// missing, or text of a length Windows accepts, and this user may change it.
pub fn check_shell_file(file: &Path, _home: &Path) -> Result<(), ShellFileError> {
    let key = open_variable(file)?;
    read(&key, file).map(drop)
}

/// Adds `block`, the folder, as the last entry of the variable, creating the variable when
/// missing; does nothing when an entry already names the folder. Returns whether the
/// variable was created.
pub fn add_path_block(file: &Path, block: &str, _home: &Path) -> Result<bool, ShellFileError> {
    let key = open_variable(file)?;
    if !path_list::is_plain_entry(block) {
        return Err(io_error(file)(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the folder's name can't be written into PATH as it is",
        )));
    }
    let current = read(&key, file)?;
    let (kind, text) = current.as_ref().map_or((REG_EXPAND_SZ, ""), |current| {
        (current.kind, &*current.text)
    });
    let Some(updated) = path_list::with_entry(text, block, expander(kind)) else {
        return Ok(false);
    };
    if updated.encode_utf16().count() > MAX_VARIABLE_LEN {
        return Err(ShellFileError::TooLarge {
            path: file.to_owned(),
        });
    }
    key.set_text(PATH_VALUE, kind, &updated)
        .map_err(io_error(file))?;
    announce();
    Ok(current.is_none())
}

/// Removes every entry naming the folder `block`, leaving the others as they were. With
/// `delete_if_empty`, a variable that ends up empty is deleted. Returns whether the folder
/// was there.
pub fn remove_path_block(
    file: &Path,
    block: &str,
    _home: &Path,
    delete_if_empty: bool,
) -> Result<bool, ShellFileError> {
    let key = open_variable(file)?;
    let Some(current) = read(&key, file)? else {
        return Ok(false);
    };
    let Some(updated) = path_list::without_entry(&current.text, block, expander(current.kind))
    else {
        return Ok(false);
    };
    if updated.is_empty() && delete_if_empty {
        key.delete_value(PATH_VALUE)
    } else {
        key.set_text(PATH_VALUE, current.kind, &updated)
    }
    .map_err(io_error(file))?;
    announce();
    Ok(true)
}

/// The variable's type and text.
struct Current {
    kind: REG_VALUE_TYPE,
    text: String,
}

fn open_variable(file: &Path) -> Result<Key, ShellFileError> {
    if file != Path::new(USER_PATH_VARIABLE) {
        return Err(ShellFileError::NotAFile {
            path: file.to_owned(),
        });
    }
    Key::open(
        HKEY_CURRENT_USER,
        ENVIRONMENT_KEY,
        KEY_QUERY_VALUE | KEY_SET_VALUE,
    )
    .map_err(io_error(file))
}

fn read(key: &Key, file: &Path) -> Result<Option<Current>, ShellFileError> {
    let too_large = || ShellFileError::TooLarge {
        path: file.to_owned(),
    };
    let value = match key.value(PATH_VALUE) {
        Ok(Some(value)) => value,
        Ok(None) => return Ok(None),
        Err(error) if error.kind() == io::ErrorKind::FileTooLarge => return Err(too_large()),
        Err(error) => return Err(io_error(file)(error)),
    };
    if !value.is_text() {
        return Err(ShellFileError::NotAFile {
            path: file.to_owned(),
        });
    }
    if value.len() > MAX_VARIABLE_LEN {
        return Err(too_large());
    }
    Ok(Some(Current {
        kind: value.kind,
        text: value.text().map_err(io_error(file))?,
    }))
}

/// What an entry means where the variable has type `kind`: Windows expands variables only in
/// values of type `REG_EXPAND_SZ`.
fn expander(kind: REG_VALUE_TYPE) -> impl Fn(&str) -> String {
    move |entry: &str| {
        if kind == REG_EXPAND_SZ && entry.contains('%') {
            registry::expand(entry).unwrap_or_else(|_| entry.to_owned())
        } else {
            entry.to_owned()
        }
    }
}

/// Tells running programs, Explorer above all, that the environment changed, so that
/// terminals started from now on see the new `PATH`. Programs that hang are skipped.
fn announce() {
    let area: Vec<u16> = "Environment".encode_utf16().chain([0]).collect();
    let mut result = 0;
    // SAFETY: the area name is NUL-terminated and outlives the call, which returns only once
    // every window took the message or timed out; result is writable.
    let sent = unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            area.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            ANNOUNCE_TIMEOUT_MS,
            &mut result,
        )
    };
    if sent == 0 {
        tracing::debug!(
            error = %io::Error::last_os_error(),
            "could not announce the changed environment"
        );
    }
}

fn io_error(path: &Path) -> impl Fn(io::Error) -> ShellFileError + '_ {
    move |source| ShellFileError::Io {
        path: path.to_owned(),
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_user_path_variable_is_ever_changed() {
        let home = Path::new(r"C:\Users\Alice");
        let file = startup_file(ShellKind::Windows, home, None);
        assert_eq!(file, Path::new(USER_PATH_VARIABLE));
        for other in [
            r"C:\Users\Alice\.profile",
            r"HKEY_CURRENT_USER\Environment\TEMP",
        ] {
            let other = Path::new(other);
            assert!(matches!(
                check_shell_file(other, home),
                Err(ShellFileError::NotAFile { .. })
            ));
            assert!(matches!(
                add_path_block(other, r"C:\bin", home),
                Err(ShellFileError::NotAFile { .. })
            ));
            assert!(matches!(
                remove_path_block(other, r"C:\bin", home, true),
                Err(ShellFileError::NotAFile { .. })
            ));
        }
    }

    #[test]
    fn entries_expand_only_where_windows_expands_them() {
        let root = std::env::var("SystemRoot").unwrap();
        let expanded = expander(REG_EXPAND_SZ)(r"%SystemRoot%\system32");
        assert_eq!(expanded, format!(r"{root}\system32"));
        let literal = expander(windows_sys::Win32::System::Registry::REG_SZ)(r"%SystemRoot%\x");
        assert_eq!(literal, r"%SystemRoot%\x");
    }
}
