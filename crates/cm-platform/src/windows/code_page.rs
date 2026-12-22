#![allow(unsafe_code)]

use std::io;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Globalization::{CP_ACP, MultiByteToWideChar, WideCharToMultiByte};

/// `value` as a program gets it that reads its command line in the computer's ANSI code page, as
/// QEMU does: Windows swaps a character that page lacks for a similar one or `?`. A folder for
/// accounts' Linux disks must come back unchanged, or QEMU could open one that only looks alike.
pub fn read_in_code_page(value: &str) -> io::Result<String> {
    let size = |length: usize| i32::try_from(length).map_err(io::Error::other);
    let wide: Vec<u16> = value.encode_utf16().collect();
    // No code page needs more than four bytes for a UTF-16 unit, or makes more than one unit of
    // a byte.
    let mut bytes = vec![0u8; wide.len() * 4];
    // SAFETY: both buffers live through the call and are as long as the lengths passed.
    let written = unsafe {
        WideCharToMultiByte(
            CP_ACP,
            0,
            wide.as_ptr(),
            size(wide.len())?,
            bytes.as_mut_ptr(),
            size(bytes.len())?,
            null(),
            null_mut(),
        )
    };
    if written <= 0 {
        return Err(io::Error::last_os_error());
    }
    let mut read = vec![0u16; bytes.len()];
    // SAFETY: the first call filled `written` bytes, and the output is as long as passed.
    let length = unsafe {
        MultiByteToWideChar(
            CP_ACP,
            0,
            bytes.as_ptr(),
            written,
            read.as_mut_ptr(),
            size(read.len())?,
        )
    };
    if length <= 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(String::from_utf16_lossy(&read[..length as usize]))
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::Globalization::{CP_UTF8, GetACP};

    use super::*;

    #[test]
    fn a_character_the_code_page_lacks_is_read_as_another() {
        for value in [r"D:\Claude Manager Linux", r"\\?\Volume{0}\a,b", "~"] {
            assert_eq!(read_in_code_page(value).unwrap(), value);
        }
        // SAFETY: takes nothing and only reads a setting.
        let page = unsafe { GetACP() };
        for value in ["Łukasz", "Données", "資料", "数据", "データ", "＂"] {
            let read = read_in_code_page(value).unwrap();
            println!("code page {page}: {value:?} is read as {read:?}");
        }
        // Only UTF-8 has every character.
        let disk = "D:\\\u{1f4be}";
        assert_eq!(read_in_code_page(disk).unwrap() == disk, page == CP_UTF8);
    }
}
