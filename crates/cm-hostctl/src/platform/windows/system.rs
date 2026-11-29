//! Which Windows this is.

#![allow(unsafe_code)]

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
};
use windows::Win32::System::SystemInformation::{
    IMAGE_FILE_MACHINE, IMAGE_FILE_MACHINE_AMD64, IMAGE_FILE_MACHINE_ARM64, IMAGE_FILE_MACHINE_I386,
};
use windows::Win32::System::Threading::{GetCurrentProcess, IsWow64Process2};
use windows::core::HSTRING;

use crate::platform::SystemInfo;

const CURRENT_VERSION: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
/// The first build of Windows 11, which still calls itself Windows 10 in ProductName.
const FIRST_WINDOWS_11_BUILD: u32 = 22_000;

pub(super) fn system() -> SystemInfo {
    let version = Version {
        product: read_string("ProductName").unwrap_or_else(|| "Windows".to_owned()),
        major: read_number("CurrentMajorVersionNumber").unwrap_or(10),
        minor: read_number("CurrentMinorVersionNumber").unwrap_or(0),
        build: read_string("CurrentBuildNumber")
            .and_then(|build| build.trim().parse().ok())
            .unwrap_or(0),
        revision: read_number("UBR"),
    };
    SystemInfo {
        os: describe(&version),
        machine: native_machine(),
    }
}

struct Version {
    product: String,
    major: u32,
    minor: u32,
    build: u32,
    revision: Option<u32>,
}

/// e.g. "Windows 11 Pro 10.0.26100.4061".
fn describe(version: &Version) -> String {
    let product = match version.product.strip_prefix("Windows 10") {
        Some(rest) if version.build >= FIRST_WINDOWS_11_BUILD => format!("Windows 11{rest}"),
        _ => version.product.clone(),
    };
    let mut number = format!("{}.{}.{}", version.major, version.minor, version.build);
    if let Some(revision) = version.revision {
        number.push_str(&format!(".{revision}"));
    }
    format!("{product} {number}")
}

fn native_machine() -> String {
    let mut process = IMAGE_FILE_MACHINE::default();
    let mut native = IMAGE_FILE_MACHINE::default();
    // SAFETY: the pseudo handle needs no closing; both out pointers are valid.
    let known = unsafe { IsWow64Process2(GetCurrentProcess(), &mut process, Some(&mut native)) };
    match native {
        _ if known.is_err() => std::env::consts::ARCH.to_owned(),
        IMAGE_FILE_MACHINE_AMD64 => "x86_64".to_owned(),
        IMAGE_FILE_MACHINE_ARM64 => "arm64".to_owned(),
        IMAGE_FILE_MACHINE_I386 => "x86".to_owned(),
        _ => std::env::consts::ARCH.to_owned(),
    }
}

fn read_string(value: &str) -> Option<String> {
    let mut buffer = [0u16; 256];
    let mut size = size_of_val(&buffer) as u32;
    // SAFETY: `buffer` is writable for `size` bytes; both names live through the call.
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &HSTRING::from(CURRENT_VERSION),
            &HSTRING::from(value),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    (result == ERROR_SUCCESS).then(|| super::wide::from_wide(&buffer))
}

fn read_number(value: &str) -> Option<u32> {
    let mut number = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `number` is a writable DWORD; both names live through the call.
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &HSTRING::from(CURRENT_VERSION),
            &HSTRING::from(value),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut number).cast()),
            Some(&mut size),
        )
    };
    (result == ERROR_SUCCESS).then_some(number)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(product: &str, build: u32, revision: Option<u32>) -> Version {
        Version {
            product: product.to_owned(),
            major: 10,
            minor: 0,
            build,
            revision,
        }
    }

    #[test]
    fn calls_windows_11_by_its_name() {
        assert_eq!(
            describe(&version("Windows 10 Pro", 26_100, Some(4061))),
            "Windows 11 Pro 10.0.26100.4061"
        );
        assert_eq!(
            describe(&version("Windows 10 Home", 19_045, None)),
            "Windows 10 Home 10.0.19045"
        );
        assert_eq!(
            describe(&version("Windows Server 2022 Datacenter", 20_348, Some(1))),
            "Windows Server 2022 Datacenter 10.0.20348.1"
        );
    }
}
