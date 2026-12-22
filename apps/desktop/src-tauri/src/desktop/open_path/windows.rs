//! Windows: which program opens a kind of file, as the registry says; nothing is started.
#![allow(unsafe_code)]

use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;

use windows_sys::Win32::Foundation::{ERROR_SUCCESS, S_OK};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ, RegCloseKey,
    RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
};
use windows_sys::Win32::UI::Shell::{
    ASSOCF, ASSOCF_INIT_IGNOREUNKNOWN, ASSOCF_IS_PROTOCOL, ASSOCF_NOTRUNCATE, ASSOCSTR,
    ASSOCSTR_APPID, ASSOCSTR_EXECUTABLE, AssocQueryStringW,
};

/// Where every browser registers itself, so that Windows can offer it as the default one.
const BROWSERS: &str = r"Software\Clients\StartMenuInternet";
const MAX_UNITS: usize = 2048;

/// Whether the default program for a file is a web browser: the one for web links, or another
/// one that is installed.
pub(super) fn opens_in_browser(file: &Path) -> bool {
    let Some(extension) = file.extension() else {
        return false;
    };
    let mut kind = OsString::from(".");
    kind.push(extension);
    let opens = |what| default_for(&kind, ASSOCF_INIT_IGNOREUNKNOWN, what);
    let takes_links = |what, app: &str| {
        ["https", "http"].into_iter().any(|scheme| {
            default_for(OsStr::new(scheme), ASSOCF_IS_PROTOCOL, what).as_deref() == Some(app)
        })
    };
    // An app from the Store has an id, and not always a program of its own.
    opens(ASSOCSTR_APPID).is_some_and(|id| takes_links(ASSOCSTR_APPID, &id))
        || opens(ASSOCSTR_EXECUTABLE).is_some_and(|program| {
            takes_links(ASSOCSTR_EXECUTABLE, &program)
                || installed_browsers()
                    .iter()
                    .any(|command| command.contains(&program))
        })
}

/// What Windows has registered for an extension or a scheme, the person's choice included; in
/// lower case, as every text here.
fn default_for(kind: &OsStr, flags: ASSOCF, what: ASSOCSTR) -> Option<String> {
    let kind = wide(kind);
    let mut buffer = [0u16; MAX_UNITS];
    let mut length = MAX_UNITS as u32;
    // SAFETY: `buffer` has `length` writable units and `kind` is NUL-terminated; a null verb
    // means the default one.
    let result = unsafe {
        AssocQueryStringW(
            flags | ASSOCF_NOTRUNCATE,
            what,
            kind.as_ptr(),
            ptr::null(),
            buffer.as_mut_ptr(),
            &mut length,
        )
    };
    (result == S_OK).then(|| text(&buffer)).flatten()
}

/// The commands that start the browsers installed here.
fn installed_browsers() -> Vec<String> {
    let path = wide(OsStr::new(BROWSERS));
    let mut commands = Vec::new();
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let mut key: HKEY = ptr::null_mut();
        // SAFETY: `path` is NUL-terminated and outlives the call; the key is closed below.
        if unsafe { RegOpenKeyExW(root, path.as_ptr(), 0, KEY_READ, &mut key) } != ERROR_SUCCESS {
            continue;
        }
        for index in 0.. {
            let mut name = [0u16; 256];
            let mut length = name.len() as u32;
            // SAFETY: `name` has `length` writable units; what else could be told is not asked
            // for, so those pointers may be null.
            let status = unsafe {
                RegEnumKeyExW(
                    key,
                    index,
                    name.as_mut_ptr(),
                    &mut length,
                    ptr::null(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                )
            };
            if status != ERROR_SUCCESS {
                break;
            }
            let name = String::from_utf16_lossy(&name[..length as usize]);
            commands.extend(value_of(key, &format!(r"{name}\shell\open\command")));
        }
        // SAFETY: the key was opened above and is not used again.
        unsafe { RegCloseKey(key) };
    }
    commands
}

/// The default value of `path` below `key`.
fn value_of(key: HKEY, path: &str) -> Option<String> {
    let path = wide(OsStr::new(path));
    let mut buffer = [0u16; MAX_UNITS];
    let mut bytes = size_of_val(&buffer) as u32;
    // SAFETY: `path` is NUL-terminated and `buffer` has `bytes` writable bytes, of which
    // RRF_RT_REG_SZ makes Windows write NUL-terminated text.
    let status = unsafe {
        RegGetValueW(
            key,
            path.as_ptr(),
            ptr::null(),
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    (status == ERROR_SUCCESS).then(|| text(&buffer)).flatten()
}

/// Up to the NUL; `None` for nothing.
fn text(buffer: &[u16]) -> Option<String> {
    let end = buffer.iter().position(|&unit| unit == 0)?;
    (end > 0).then(|| String::from_utf16_lossy(&buffer[..end]).to_lowercase())
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(std::iter::once(0)).collect()
}
