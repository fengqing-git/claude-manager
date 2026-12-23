//! Memory for the node table. A block this size stays charged to the process after `free`: macOS
//! takes it back only once other large blocks have come and gone for a while, and a file server
//! at rest has none. A mapping is gone the moment it is unmapped.

use std::alloc::Layout;
use std::ptr::{self, NonNull};

use allocator_api2::alloc::{AllocError, Allocator, Global};

/// Blocks from here up are mappings of their own.
const MAPPED_BYTES: usize = 64 << 10;
/// What every mapping is aligned to at least: the smallest page a Mac has.
const MAPPED_ALIGN: usize = 4 << 10;

#[derive(Clone, Copy, Default)]
pub(super) struct Pages;

fn is_mapped(layout: Layout) -> bool {
    layout.size() >= MAPPED_BYTES && layout.align() <= MAPPED_ALIGN
}

// SAFETY: a block is returned with exactly the length asked for, so any layout that fits it is
// the one it was allocated with, and `is_mapped` sends it back to where it came from. Blocks do
// not depend on the `Pages` they came from, which has no state.
unsafe impl Allocator for Pages {
    fn allocate(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
        if !is_mapped(layout) {
            return Global.allocate(layout);
        }
        // SAFETY: a new private mapping at an address the system picks touches no other memory.
        let start = unsafe {
            libc::mmap(
                ptr::null_mut(),
                layout.size(),
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANON,
                -1,
                0,
            )
        };
        if start == libc::MAP_FAILED {
            return Err(AllocError);
        }
        let start = NonNull::new(start.cast()).ok_or(AllocError)?;
        Ok(NonNull::slice_from_raw_parts(start, layout.size()))
    }

    unsafe fn deallocate(&self, block: NonNull<u8>, layout: Layout) {
        if is_mapped(layout) {
            // SAFETY: `allocate` mapped exactly this range, and the caller uses it no more.
            let result = unsafe { libc::munmap(block.as_ptr().cast(), layout.size()) };
            debug_assert_eq!(result, 0);
        } else {
            // SAFETY: `allocate` got this block from `Global`; the rest is the caller's promise.
            unsafe { Global.deallocate(block, layout) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Activity Monitor shows as this process's memory.
    fn footprint() -> usize {
        // SAFETY: plain integers, for which all zeroes is a valid value.
        let mut usage: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
        // SAFETY: the buffer is the struct this flavor fills in.
        let result = unsafe {
            libc::proc_pid_rusage(
                libc::getpid(),
                libc::RUSAGE_INFO_V4,
                (&raw mut usage).cast(),
            )
        };
        assert_eq!(result, 0);
        usage.ri_phys_footprint as usize
    }

    /// Fills a block and gives it back. Says how much more the process held with it, and after.
    fn fill_and_give_back(size: usize) -> (usize, usize) {
        let layout = Layout::from_size_align(size, 16).expect("layout");
        let before = footprint();
        let block = Pages.allocate(layout).expect("block").cast::<u8>();
        // SAFETY: the block is `size` writable bytes.
        unsafe { block.write_bytes(1, size) };
        let with_it = footprint();
        // SAFETY: allocated above with this layout, and not used again.
        unsafe { Pages.deallocate(block, layout) };
        (
            with_it.saturating_sub(before),
            footprint().saturating_sub(before),
        )
    }

    #[test]
    fn a_big_block_leaves_the_process_the_moment_it_is_given_back() {
        const SIZE: usize = 64 << 20;
        // Other tests in this process allocate meanwhile, so one clear round is enough.
        let rounds: Vec<_> = (0..10).map(|_| fill_and_give_back(SIZE)).collect();
        assert!(
            rounds
                .iter()
                .any(|&(with_it, after)| with_it > SIZE / 4 * 3 && after < SIZE / 4),
            "{rounds:?}"
        );
    }

    #[test]
    fn small_and_strangely_aligned_blocks_work_too() {
        for (size, align) in [(1, 1), (MAPPED_BYTES - 1, 8), (MAPPED_BYTES, 1 << 16)] {
            let layout = Layout::from_size_align(size, align).expect("layout");
            let block = Pages.allocate(layout).expect("block");
            assert_eq!(block.len(), size);
            assert_eq!(block.cast::<u8>().addr().get() % align, 0);
            // SAFETY: `size` writable bytes, allocated above with this layout.
            unsafe {
                block.cast::<u8>().write_bytes(1, size);
                Pages.deallocate(block.cast(), layout);
            }
        }
    }
}
