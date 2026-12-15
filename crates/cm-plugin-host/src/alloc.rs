//! A ceiling on the host's own heap. The plugin's linear memory has its limit in Wasmtime; this
//! one covers what the host allocates on the plugin's behalf, such as the values a call is
//! converted into, which a hostile plugin could otherwise make many times larger than its own
//! memory. Going over it ends the process at once.
#![allow(unsafe_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

#[global_allocator]
static HEAP: Capped = Capped {
    used: AtomicUsize::new(0),
    cap: AtomicUsize::new(usize::MAX),
};

struct Capped {
    used: AtomicUsize,
    cap: AtomicUsize,
}

/// From now on the heap may hold at most `bytes`.
pub(crate) fn cap(bytes: usize) {
    HEAP.cap.store(bytes, Ordering::Relaxed);
}

/// What the heap holds now.
pub(crate) fn used() -> usize {
    HEAP.used.load(Ordering::Relaxed)
}

impl Capped {
    fn take(&self, size: usize) {
        let before = self.used.fetch_add(size, Ordering::Relaxed);
        if before.saturating_add(size) > self.cap.load(Ordering::Relaxed) {
            over();
        }
    }
}

// SAFETY: every call is passed on to the system allocator unchanged; only sizes are counted.
unsafe impl GlobalAlloc for Capped {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        self.take(layout.size());
        // SAFETY: the caller upholds `GlobalAlloc::alloc`'s contract, which is System's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        self.take(layout.size());
        // SAFETY: as in `alloc`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        self.used.fetch_sub(layout.size(), Ordering::Relaxed);
        // SAFETY: `ptr` came from this allocator, which is System's, with this layout.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if new_size > layout.size() {
            self.take(new_size - layout.size());
        } else {
            self.used
                .fetch_sub(layout.size() - new_size, Ordering::Relaxed);
        }
        // SAFETY: as in `dealloc`, and `new_size` is the caller's.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

/// Ends the process without allocating, unwinding or leaving a crash report.
fn over() -> ! {
    const MESSAGE: &[u8] =
        b"cm-plugin-host: the plugin made the host use more memory than it may\n";
    #[cfg(unix)]
    {
        // SAFETY: writing a static buffer to standard error and exiting take no locks.
        unsafe {
            libc_write(2, MESSAGE.as_ptr().cast(), MESSAGE.len());
            libc_exit(crate::Exit::Crashed as i32)
        }
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        let _ = MESSAGE;
        // SAFETY: terminating this process with its own pseudo handle.
        unsafe { TerminateProcess(GetCurrentProcess(), crate::Exit::Crashed as u32) };
        std::process::abort()
    }
}

#[cfg(unix)]
unsafe extern "C" {
    #[link_name = "write"]
    fn libc_write(fd: i32, buf: *const std::ffi::c_void, count: usize) -> isize;
    #[link_name = "_exit"]
    fn libc_exit(status: i32) -> !;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocations_are_counted_both_ways() {
        let heap = Capped {
            used: AtomicUsize::new(0),
            cap: AtomicUsize::new(usize::MAX),
        };
        let layout = Layout::from_size_align(4096, 8).unwrap();
        // SAFETY: each block is freed once, with the layout it was allocated with.
        unsafe {
            let block = heap.alloc(layout);
            assert_eq!(heap.used.load(Ordering::Relaxed), 4096);
            let block = heap.realloc(block, layout, 100);
            assert_eq!(heap.used.load(Ordering::Relaxed), 100);
            let larger = Layout::from_size_align(100, 8).unwrap();
            let block = heap.realloc(block, larger, 10_000);
            assert_eq!(heap.used.load(Ordering::Relaxed), 10_000);
            heap.dealloc(block, Layout::from_size_align(10_000, 8).unwrap());
        }
        assert_eq!(heap.used.load(Ordering::Relaxed), 0);
        assert!(used() > 0);
    }
}
