//! The mmap side of guest RAM: validating the frontend's memory table and owning the mappings.
#![allow(unsafe_code)]

use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::ptr::{self, NonNull};

use nix::sys::stat::fstat;

/// One entry of the frontend's memory table, not yet trusted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RegionLayout {
    pub(crate) guest_phys_addr: u64,
    pub(crate) size: u64,
    pub(crate) userspace_addr: u64,
    pub(crate) mmap_offset: u64,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum MapError {
    #[error("{regions} memory regions came with {descriptors} file descriptors")]
    DescriptorCount { regions: usize, descriptors: usize },
    #[error("memory region {index} has an invalid size or address range")]
    InvalidRange { index: usize },
    #[error("memory regions overlap")]
    Overlap,
    #[error("the file behind memory region {index} is too small")]
    FileTooSmall { index: usize },
    #[error("cannot inspect the file behind memory region {index}")]
    Inspect {
        index: usize,
        #[source]
        source: nix::Error,
    },
    #[error("cannot map memory region {index}")]
    Map {
        index: usize,
        #[source]
        source: io::Error,
    },
}

/// How much of a region one `mmap` maps afresh, so other threads touching it wait only briefly.
const REMAP_SLICE: usize = 64 << 20;

/// One region of guest RAM, mapped for as long as this value lives.
pub(super) struct MappedRegion {
    pub(super) guest_phys_addr: u64,
    pub(super) userspace_addr: u64,
    pub(super) size: usize,
    pub(super) start: NonNull<u8>,
    mapping: NonNull<libc::c_void>,
    mapping_len: usize,
    /// The file behind the mapping and where the mapping starts in it; `None` for a test's
    /// anonymous memory.
    backing: Option<(OwnedFd, libc::off_t)>,
}

impl MappedRegion {
    pub(super) fn map(index: usize, layout: &RegionLayout, fd: OwnedFd) -> Result<Self, MapError> {
        let invalid = || MapError::InvalidRange { index };
        let stat = fstat(fd.as_fd()).map_err(|source| MapError::Inspect { index, source })?;
        let file_size = u64::try_from(stat.st_size).map_err(|_| invalid())?;
        let end = layout
            .mmap_offset
            .checked_add(layout.size)
            .ok_or_else(invalid)?;
        if end > file_size {
            return Err(MapError::FileTooSmall { index });
        }

        let lead = layout.mmap_offset & (page_size() - 1);
        let file_offset =
            libc::off_t::try_from(layout.mmap_offset - lead).map_err(|_| invalid())?;
        let size = usize::try_from(layout.size).map_err(|_| invalid())?;
        let lead = usize::try_from(lead).map_err(|_| invalid())?;
        let mapping_len = size.checked_add(lead).ok_or_else(invalid)?;

        // SAFETY: a new shared mapping at an address the kernel picks aliases nothing in this
        // process, and the length and offset were checked against the file above.
        let mapped = unsafe {
            libc::mmap(
                ptr::null_mut(),
                mapping_len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd.as_raw_fd(),
                file_offset,
            )
        };
        if mapped == libc::MAP_FAILED {
            let source = io::Error::last_os_error();
            return Err(MapError::Map { index, source });
        }
        let mut region = Self::from_mapping(layout, mapped, mapping_len, lead)
            .ok_or(MapError::InvalidRange { index })?;
        region.backing = Some((fd, file_offset));
        Ok(region)
    }

    /// Maps the region afresh over itself, so this process's page tables drop every entry
    /// for it; the next access maps a page in again. macOS charges a page once per mapping,
    /// and the hypervisor maps guest RAM too, so every page this process read or wrote (what
    /// Linux reads from a shared folder above all) otherwise counted twice for as long as
    /// Linux kept it. Each slice is swapped in one step (`map_again`): another thread touching
    /// it meanwhile waits for the new mapping instead of finding a hole, and the memory itself
    /// stays as it is.
    pub(super) fn remap(&self) -> io::Result<()> {
        self.remap_in_slices(REMAP_SLICE)
    }

    pub(super) fn remap_in_slices(&self, slice: usize) -> io::Result<()> {
        let Some((fd, file_offset)) = &self.backing else {
            return Ok(());
        };
        let mut done = 0;
        while done < self.mapping_len {
            let len = slice.min(self.mapping_len - done);
            let offset = libc::off_t::try_from(done)
                .ok()
                .and_then(|done| file_offset.checked_add(done))
                .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
            // SAFETY: `done + len` lies within the mapping this region owns.
            let at = unsafe { self.mapping.as_ptr().cast::<u8>().add(done) };
            // SAFETY: the caller keeps the region alive for the call, and `at..at + len` is part
            // of the mapping of `fd` at `offset`, read-write and shared.
            unsafe { map_again(at, len, fd.as_fd(), offset)? };
            done += len;
        }
        Ok(())
    }

    fn from_mapping(
        layout: &RegionLayout,
        mapped: *mut libc::c_void,
        mapping_len: usize,
        lead: usize,
    ) -> Option<Self> {
        let mapping = NonNull::new(mapped)?;
        // SAFETY: `lead` is less than a page and `mapping_len` is at least `lead` plus a
        // non-empty region, so the result stays inside the mapping.
        let start = unsafe { mapping.cast::<u8>().add(lead) };
        Some(Self {
            guest_phys_addr: layout.guest_phys_addr,
            userspace_addr: layout.userspace_addr,
            size: mapping_len - lead,
            start,
            mapping,
            mapping_len,
            backing: None,
        })
    }

    /// Maps anonymous memory, as a test's guest RAM.
    #[cfg(test)]
    pub(super) fn anonymous(guest_phys_addr: u64, userspace_addr: u64, size: usize) -> Self {
        let layout = RegionLayout {
            guest_phys_addr,
            size: size as u64,
            userspace_addr,
            mmap_offset: 0,
        };
        // SAFETY: a new anonymous mapping aliases nothing.
        let mapped = unsafe {
            libc::mmap(
                ptr::null_mut(),
                size,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_ANON | libc::MAP_PRIVATE,
                -1,
                0,
            )
        };
        assert_ne!(mapped, libc::MAP_FAILED);
        Self::from_mapping(&layout, mapped, size, 0).unwrap()
    }
}

impl Drop for MappedRegion {
    fn drop(&mut self) {
        // SAFETY: this region owns the mapping, and every access borrows the `GuestMemory` that
        // owns this region, so nothing can use it after this point.
        let result = unsafe { libc::munmap(self.mapping.as_ptr(), self.mapping_len) };
        if result != 0 {
            tracing::warn!(error = %io::Error::last_os_error(), "munmap of guest memory failed");
        }
    }
}

/// Replaces `at..at + len` with a new mapping of the same memory in one step.
///
/// `mmap(MAP_FIXED)` cannot do that on macOS for QEMU's guest RAM, a POSIX shared memory
/// object: it first reserves the range with no access and maps the object over it only after
/// dropping the map lock, so a thread touching the range in between died of SIGBUS.
/// `mach_vm_remap` of the range onto itself swaps the map entries under one hold of the lock.
///
/// # Safety
/// `at..at + len` must be one read-write shared mapping of `_fd` at `_offset` that the caller
/// owns and keeps alive for the call.
#[cfg(target_os = "macos")]
unsafe fn map_again(
    at: *mut u8,
    len: usize,
    _fd: BorrowedFd<'_>,
    _offset: libc::off_t,
) -> io::Result<()> {
    let read_write = libc::VM_PROT_READ | libc::VM_PROT_WRITE;
    let start = at as libc::mach_vm_address_t;
    let mut target = start;
    let (mut current, mut maximum) = (libc::VM_PROT_NONE, libc::VM_PROT_NONE);
    // SAFETY: the caller owns the range, so replacing it with a share of itself (`copy` false)
    // at the same address changes no memory and aliases nothing else.
    let result = unsafe {
        let task = mach::mach_task_self_;
        mach::mach_vm_remap(
            task,
            &raw mut target,
            len as libc::mach_vm_size_t,
            0,
            mach::VM_FLAGS_FIXED | mach::VM_FLAGS_OVERWRITE,
            task,
            start,
            0,
            &raw mut current,
            &raw mut maximum,
            libc::VM_INHERIT_SHARE as libc::vm_inherit_t,
        )
    };
    if result != libc::KERN_SUCCESS {
        return Err(io::Error::other(format!(
            "mach_vm_remap failed with {result}"
        )));
    }
    if target != start || current & read_write != read_write {
        return Err(io::Error::other(
            "mach_vm_remap moved the mapping or dropped its access",
        ));
    }
    Ok(())
}

/// Elsewhere `mmap(MAP_FIXED)` replaces the range under the map lock.
///
/// # Safety
/// As on macOS.
#[cfg(not(target_os = "macos"))]
unsafe fn map_again(
    at: *mut u8,
    len: usize,
    fd: BorrowedFd<'_>,
    offset: libc::off_t,
) -> io::Result<()> {
    // SAFETY: the caller owns the range and it maps `fd` at `offset`, so this maps the same
    // memory with the same protection and touches nothing else.
    let mapped = unsafe {
        libc::mmap(
            at.cast(),
            len,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED | libc::MAP_FIXED,
            fd.as_raw_fd(),
            offset,
        )
    };
    if mapped == at.cast() {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(target_os = "macos")]
mod mach {
    pub(super) const VM_FLAGS_FIXED: libc::c_int = 0x0000;
    pub(super) const VM_FLAGS_OVERWRITE: libc::c_int = 0x4000;

    unsafe extern "C" {
        pub(super) static mach_task_self_: libc::mach_port_t;

        pub(super) fn mach_vm_remap(
            target_task: libc::vm_map_t,
            target_address: *mut libc::mach_vm_address_t,
            size: libc::mach_vm_size_t,
            mask: libc::mach_vm_offset_t,
            flags: libc::c_int,
            src_task: libc::vm_map_t,
            src_address: libc::mach_vm_address_t,
            copy: libc::boolean_t,
            cur_protection: *mut libc::vm_prot_t,
            max_protection: *mut libc::vm_prot_t,
            inheritance: libc::vm_inherit_t,
        ) -> libc::kern_return_t;
    }
}

pub(super) fn validate_layouts(layouts: &[RegionLayout]) -> Result<(), MapError> {
    let mut guest_ranges = Vec::with_capacity(layouts.len());
    let mut user_ranges = Vec::with_capacity(layouts.len());
    for (index, layout) in layouts.iter().enumerate() {
        let invalid = || MapError::InvalidRange { index };
        if layout.size == 0 {
            return Err(invalid());
        }
        let guest_end = layout
            .guest_phys_addr
            .checked_add(layout.size)
            .ok_or_else(invalid)?;
        let user_end = layout
            .userspace_addr
            .checked_add(layout.size)
            .ok_or_else(invalid)?;
        guest_ranges.push((layout.guest_phys_addr, guest_end));
        user_ranges.push((layout.userspace_addr, user_end));
    }
    if has_overlap(guest_ranges) || has_overlap(user_ranges) {
        return Err(MapError::Overlap);
    }
    Ok(())
}

fn has_overlap(mut ranges: Vec<(u64, u64)>) -> bool {
    ranges.sort_unstable();
    ranges.windows(2).any(|pair| pair[0].1 > pair[1].0)
}

fn page_size() -> u64 {
    // SAFETY: sysconf has no preconditions.
    let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    u64::try_from(size)
        .ok()
        .filter(|size| size.is_power_of_two())
        .expect("the system page size is a positive power of two")
}
