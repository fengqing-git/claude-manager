//! How much memory this Mac has and how much a process uses, for the limits the daemon keeps on
//! the programs it starts.
#![allow(unsafe_code)]

use std::io;
use std::mem::{self, MaybeUninit};
use std::ptr;

/// The installed memory in bytes (`hw.memsize`).
pub fn physical_memory_bytes() -> io::Result<u64> {
    let mut value: u64 = 0;
    let mut len = mem::size_of::<u64>();
    // SAFETY: the name is NUL-terminated, `value` is valid for writes of `len` bytes, and no new
    // value is passed.
    let result = unsafe {
        libc::sysctlbyname(
            c"hw.memsize".as_ptr(),
            (&raw mut value).cast(),
            &mut len,
            ptr::null_mut(),
            0,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    if len != mem::size_of::<u64>() || value == 0 {
        return Err(io::Error::other("hw.memsize is not a byte count"));
    }
    Ok(value)
}

/// The physical footprint of `pid`, the figure Activity Monitor shows as its memory; `None` once
/// the process is gone.
pub fn process_footprint(pid: u32) -> io::Result<Option<u64>> {
    let pid = libc::pid_t::try_from(pid)
        .ok()
        .filter(|pid| *pid > 0)
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let mut usage = MaybeUninit::<libc::rusage_info_v4>::zeroed();
    // SAFETY: `usage` is valid for writes of one `rusage_info_v4`, the record the V4 flavor fills.
    let result =
        unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V4, usage.as_mut_ptr().cast()) };
    if result != 0 {
        let error = io::Error::last_os_error();
        return match error.raw_os_error() {
            Some(libc::ESRCH) => Ok(None),
            _ => Err(error),
        };
    }
    // SAFETY: the record started zeroed and the call filled it in; every bit pattern is valid.
    Ok(Some(unsafe { usage.assume_init() }.ri_phys_footprint))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_the_installed_memory() {
        assert!(physical_memory_bytes().unwrap() >= 1 << 30);
    }

    #[test]
    fn footprint_grows_with_memory_this_process_writes() {
        let before = process_footprint(std::process::id()).unwrap().unwrap();
        let size = 256 << 20;
        let mut block = vec![0u8; size];
        for page in block.chunks_mut(4096) {
            page[0] = 1;
        }
        let after = process_footprint(std::process::id()).unwrap().unwrap();
        std::hint::black_box(&block);
        assert!(after >= before + (size as u64) / 2, "{before} -> {after}");
    }

    #[test]
    fn a_process_that_is_gone_has_no_footprint() {
        let mut child =
            crate::spawn_std_child(&mut std::process::Command::new("/usr/bin/true")).unwrap();
        let pid = child.id();
        child.wait().unwrap();
        assert_eq!(process_footprint(pid).unwrap(), None);
    }

    #[test]
    fn refuses_pids_that_name_no_single_process() {
        for pid in [0, u32::MAX] {
            assert_eq!(
                process_footprint(pid).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
        }
    }
}
