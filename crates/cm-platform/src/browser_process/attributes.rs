#![allow(unsafe_code)]

use std::io;

type Disclaim = unsafe extern "C" fn(*mut libc::posix_spawnattr_t, libc::c_int) -> libc::c_int;

unsafe extern "C" {
    fn posix_spawnattr_set_csm_np(attributes: *const libc::posix_spawnattr_t, flags: u32) -> i32;
}

pub(super) fn configure(
    attributes: &mut libc::posix_spawnattr_t,
    disclaim: bool,
    mitigations: bool,
) -> io::Result<()> {
    if disclaim {
        // SAFETY: the symbol name is a static NUL-terminated string.
        let symbol = unsafe {
            libc::dlsym(
                libc::RTLD_DEFAULT,
                c"responsibility_spawnattrs_setdisclaim".as_ptr(),
            )
        };
        if symbol.is_null() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "browser responsibility API unavailable",
            ));
        }
        // SAFETY: this Apple symbol has the declared spawn-attribute signature.
        let function = unsafe { std::mem::transmute::<*mut libc::c_void, Disclaim>(symbol) };
        // SAFETY: the caller supplied a live initialized attribute object.
        let status = unsafe { function(attributes, 1) };
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status));
        }
    }
    if mitigations {
        // SAFETY: the caller supplied a live initialized attribute object; 1 is POSIX_SPAWN_NP_CSM_ALL.
        let status = unsafe { posix_spawnattr_set_csm_np(attributes, 1) };
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status));
        }
    }
    Ok(())
}
