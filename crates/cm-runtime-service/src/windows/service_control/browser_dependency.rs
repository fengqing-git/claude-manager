use std::io;
use std::mem::size_of_val;
use std::ptr::{null, null_mut};

use windows_sys::Win32::System::Services::*;

use super::{ServiceConfig, ServiceHandle, denied};
use crate::windows::firewall::browser::bfe_dependencies;

pub(super) fn configured(config: &ServiceConfig) -> io::Result<bool> {
    Ok(dependencies(config)?
        .iter()
        .any(|name| name.eq_ignore_ascii_case("BFE")))
}

pub(super) fn ensure(service: &ServiceHandle) -> io::Result<()> {
    let config = ServiceConfig::query(service)?;
    if configured(&config)? {
        return Ok(());
    }
    let names = bfe_dependencies(&dependencies(&config)?)?;
    // SAFETY: the fixed service was authenticated; only its dependency list changes.
    if unsafe {
        ChangeServiceConfigW(
            service.0,
            SERVICE_NO_CHANGE,
            SERVICE_NO_CHANGE,
            SERVICE_NO_CHANGE,
            null(),
            null(),
            null_mut(),
            names.as_ptr(),
            null(),
            null(),
            null(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    if !configured(&ServiceConfig::query(service)?)? {
        return Err(denied());
    }
    Ok(())
}

fn dependencies(config: &ServiceConfig) -> io::Result<Vec<String>> {
    let pointer = config.get().lpDependencies;
    if pointer.is_null() {
        return Ok(Vec::new());
    }
    let base = config.0.as_ptr() as usize;
    let end = base + size_of_val(config.0.as_slice());
    let start = pointer as usize;
    if start < base || start >= end || !start.is_multiple_of(2) {
        return Err(denied());
    }
    // SAFETY: QueryServiceConfigW returns strings inside this live aligned allocation.
    let units = unsafe { std::slice::from_raw_parts(pointer, (end - start) / 2) };
    let mut result = Vec::new();
    let mut offset = 0;
    while let Some(&unit) = units.get(offset) {
        if unit == 0 {
            return Ok(result);
        }
        let length = units[offset..]
            .iter()
            .position(|unit| *unit == 0)
            .ok_or_else(denied)?;
        result.push(String::from_utf16(&units[offset..offset + length]).map_err(io::Error::other)?);
        offset += length + 1;
    }
    Err(denied())
}
