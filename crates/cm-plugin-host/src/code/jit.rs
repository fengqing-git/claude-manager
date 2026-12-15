//! `MAP_JIT` memory for compiled components on macOS.
#![allow(unsafe_code)]

use std::io;
use std::ptr::{NonNull, null_mut};

unsafe extern "C" {
    #[cfg(target_arch = "aarch64")]
    fn pthread_jit_write_protect_np(enabled: libc::c_int);
    fn sys_icache_invalidate(start: *mut libc::c_void, len: libc::size_t);
}

/// Wasmtime's hook for making code executable. A `MAP_JIT` region is executable from the start;
/// only the instruction cache has to learn about the copy.
pub(super) struct Published;

impl wasmtime::CustomCodeMemory for Published {
    fn required_alignment(&self) -> usize {
        1
    }

    fn publish_executable(&self, ptr: *const u8, len: usize) -> wasmtime::Result<()> {
        // SAFETY: Wasmtime passes a range inside the region `copy` mapped.
        unsafe { sys_icache_invalidate(ptr.cast_mut().cast(), len) };
        Ok(())
    }

    fn unpublish_executable(&self, _ptr: *const u8, _len: usize) -> wasmtime::Result<()> {
        Ok(())
    }
}

/// A copy of `bytes` in new `MAP_JIT` memory. The memory is kept until the process ends: the
/// component and every instance of it run from it.
pub(super) fn copy(bytes: &[u8]) -> io::Result<NonNull<[u8]>> {
    if bytes.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "no compiled code",
        ));
    }
    // SAFETY: a new private anonymous mapping; nothing else refers to its address.
    let region = unsafe {
        libc::mmap(
            null_mut(),
            bytes.len(),
            libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC,
            libc::MAP_PRIVATE | libc::MAP_ANON | libc::MAP_JIT,
            -1,
            0,
        )
    };
    if region == libc::MAP_FAILED {
        let error = io::Error::last_os_error();
        return Err(io::Error::new(
            error.kind(),
            format!("no memory for compiled code ({error}); is the program signed with allow-jit?"),
        ));
    }
    // SAFETY: the region is at least `bytes.len()` long and no thread runs code from it yet;
    // this thread makes it writable for the copy alone.
    unsafe {
        writable(true);
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), region.cast::<u8>(), bytes.len());
        writable(false);
        sys_icache_invalidate(region, bytes.len());
    }
    let start = NonNull::new(region.cast::<u8>()).ok_or_else(io::Error::last_os_error)?;
    Ok(NonNull::slice_from_raw_parts(start, bytes.len()))
}

/// `MAP_JIT` memory is either writable or executable for each thread at a time.
///
/// # Safety
///
/// While writable, this thread must not run code from any `MAP_JIT` region.
unsafe fn writable(on: bool) {
    #[cfg(target_arch = "aarch64")]
    // SAFETY: switches this thread's view of `MAP_JIT` memory only.
    unsafe {
        pthread_jit_write_protect_np(libc::c_int::from(!on))
    };
    #[cfg(not(target_arch = "aarch64"))]
    let _ = on;
}
