#![allow(unsafe_code)]
use std::io;

pub(super) fn quote(value: &str) -> String {
    let mut result = String::from("\"");
    let mut slashes = 0;
    for character in value.chars() {
        if character == '\\' {
            slashes += 1;
            continue;
        }
        result.extend(std::iter::repeat_n(
            '\\',
            slashes * if character == '"' { 2 } else { 1 },
        ));
        slashes = 0;
        if character == '"' {
            result.push('\\');
        }
        result.push(character);
    }
    result.extend(std::iter::repeat_n('\\', slashes * 2));
    result.push('"');
    result
}

pub(super) fn system_directory() -> io::Result<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let mut value = vec![0u16; 32768];
    // SAFETY: the bounded buffer belongs to this call; this API does not consult process environment.
    let length = unsafe {
        windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW(
            value.as_mut_ptr(),
            value.len() as u32,
        )
    };
    if length == 0 || length as usize >= value.len() {
        return Err(io::Error::last_os_error());
    }
    Ok(std::ffi::OsString::from_wide(&value[..length as usize]).into())
}
