//! Windows: VS Code when a `vscode:` handler is registered and its program exists, Notepad from
//! System32 for files otherwise, File Explorer for folders. The registry is read first so that
//! Windows never shows its "you'll need a new app to open this link" dialog.
#![allow(unsafe_code)]

use std::ffi::{OsStr, OsString};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::ptr;

use windows_sys::Win32::Foundation::{E_POINTER, ERROR_SUCCESS, S_OK};
use windows_sys::Win32::System::Registry::{HKEY_CLASSES_ROOT, RRF_RT_ANY, RegGetValueW};
use windows_sys::Win32::UI::Shell::{
    ASSOCF_IS_PROTOCOL, ASSOCF_NOTRUNCATE, ASSOCSTR_EXECUTABLE, AssocQueryStringW,
};

use super::launch::Action;
use crate::error::ShellError;

const SCHEME: &str = "vscode";
const NOTEPAD: &str = "notepad.exe";
/// Windows paths never exceed this many UTF-16 units.
const MAX_PATH_UNITS: u32 = 32_768;

pub(super) fn has_vscode() -> bool {
    is_url_protocol() && handler().is_some_and(|program| program.is_absolute() && program.is_file())
}

pub(super) fn run(action: &Action) -> Result<(), ShellError> {
    match action {
        Action::VsCode(url) => tauri_plugin_opener::open_url(url, None::<&str>)
            .map_err(|error| launch("VS Code", without_path(error))),
        Action::TextEditor(path) => {
            let notepad = cm_platform::command_prompt()
                .map(|prompt| prompt.with_file_name(NOTEPAD))
                .map_err(|source| launch("Notepad", source))?;
            cm_platform::spawn_detached(&notepad, &[path.as_os_str()], |_| true)
                .map(drop)
                .map_err(|source| launch("Notepad", source))
        }
        Action::FileManager(path) => tauri_plugin_opener::reveal_item_in_dir(path)
            .map_err(|error| launch("File Explorer", without_path(error))),
    }
}

fn launch(what: &'static str, source: io::Error) -> ShellError {
    ShellError::Launch { what, source }
}

/// The opener's own errors can carry the path; only causes that never do are kept.
fn without_path(error: tauri_plugin_opener::Error) -> io::Error {
    match error {
        tauri_plugin_opener::Error::Io(source) => source,
        tauri_plugin_opener::Error::Win32Error(source) => io::Error::other(source),
        _ => io::Error::other("Windows refused to open it"),
    }
}

/// `HKEY_CLASSES_ROOT\vscode` is marked as a URL protocol, as VS Code's installer leaves it.
fn is_url_protocol() -> bool {
    let key = wide(OsStr::new(SCHEME));
    let value = wide(OsStr::new("URL Protocol"));
    // SAFETY: both strings are NUL-terminated and outlive the call; no data is asked for, so
    // the type, data and size pointers may all be null.
    let status = unsafe {
        RegGetValueW(
            HKEY_CLASSES_ROOT,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_ANY,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        )
    };
    status == ERROR_SUCCESS
}

/// The program Windows starts for a `vscode:` link, the person's choice of handler included.
fn handler() -> Option<PathBuf> {
    let scheme = wide(OsStr::new(SCHEME));
    let mut buffer = vec![0u16; 512];
    for _ in 0..2 {
        let mut length = u32::try_from(buffer.len()).ok()?;
        // SAFETY: `buffer` has `length` writable units and `scheme` is NUL-terminated; a null
        // verb means the default one.
        let result = unsafe {
            AssocQueryStringW(
                ASSOCF_IS_PROTOCOL | ASSOCF_NOTRUNCATE,
                ASSOCSTR_EXECUTABLE,
                scheme.as_ptr(),
                ptr::null(),
                buffer.as_mut_ptr(),
                &mut length,
            )
        };
        if result == S_OK {
            let end = buffer.iter().position(|&unit| unit == 0)?;
            return Some(PathBuf::from(OsString::from_wide(&buffer[..end])));
        }
        // Too small: `length` is the size needed, the terminating NUL included.
        if result != E_POINTER || length > MAX_PATH_UNITS || length as usize <= buffer.len() {
            return None;
        }
        buffer.resize(length as usize, 0);
    }
    None
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(std::iter::once(0)).collect()
}
