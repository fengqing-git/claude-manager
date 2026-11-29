//! Guest RAM mapped into this process.
//!
//! This is the only code that follows pointers into guest memory. The guest can change that
//! memory at any moment, so it is never reached through Rust references: only volatile accesses
//! and the kernel touch it. Everything else works with checked [`GuestRange`]s.
#![allow(unsafe_code)]

use std::io;
use std::os::fd::{AsRawFd, BorrowedFd, OwnedFd};
use std::sync::{Arc, Weak};
use std::time::Duration;

use super::guest_mapping::{MapError, MappedRegion, RegionLayout, validate_layouts};

const MAX_IOVECS: usize = libc::IOV_MAX as usize;
/// How often [`GuestMemory::keep_charged_once`] maps the table afresh.
const REMAP_EVERY: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum GuestAccessError {
    #[error("the access is outside guest memory")]
    OutOfBounds,
    #[error("the access is misaligned")]
    Misaligned,
}

/// A byte range inside one mapped region. Every access checks it against the mappings again, so
/// a stale range can fail but can never reach outside them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GuestRange {
    region: usize,
    offset: usize,
    len: usize,
}

impl GuestRange {
    pub(crate) fn len(self) -> usize {
        self.len
    }

    /// The part of this range from `skip` on, at most `len` bytes long.
    pub(crate) fn subrange(self, skip: usize, len: usize) -> Option<Self> {
        let remaining = self.len.checked_sub(skip)?;
        Some(Self {
            region: self.region,
            offset: self.offset.checked_add(skip)?,
            len: len.min(remaining),
        })
    }
}

/// The mappings for one memory table. Dropping it unmaps them.
pub(crate) struct GuestMemory {
    regions: Vec<MappedRegion>,
}

// SAFETY: the raw pointers refer to shared mappings owned by this value. They are only used
// through volatile accesses and system calls, which are valid from any thread, and no references
// to the memory are handed out.
unsafe impl Send for GuestMemory {}
// SAFETY: as above; `&self` access only performs those same volatile accesses and system calls.
unsafe impl Sync for GuestMemory {}

impl GuestMemory {
    /// Validates the table and maps every region. Nothing is kept mapped on failure.
    pub(crate) fn map(layouts: &[RegionLayout], fds: Vec<OwnedFd>) -> Result<Self, MapError> {
        if layouts.len() != fds.len() {
            return Err(MapError::DescriptorCount {
                regions: layouts.len(),
                descriptors: fds.len(),
            });
        }
        validate_layouts(layouts)?;
        let mut regions = Vec::with_capacity(layouts.len());
        for (index, (layout, fd)) in layouts.iter().zip(fds).enumerate() {
            regions.push(MappedRegion::map(index, layout, fd)?);
        }
        Ok(Self { regions })
    }

    /// Maps every region afresh over itself (`MappedRegion::remap`).
    pub(crate) fn remap(&self) -> io::Result<()> {
        self.regions.iter().try_for_each(MappedRegion::remap)
    }

    /// Maps the table afresh every [`REMAP_EVERY`] for as long as it is in use, so a page this
    /// process touched counts towards its footprint for seconds, not for as long as Linux
    /// keeps it. The thread holds the table only while it maps, never a range it no longer
    /// owns, and ends once the table is gone; a replaced table may outlive its replacement by
    /// that one call. A failed map leaves part of guest RAM unmapped, so it aborts: the next
    /// access would fault anyway.
    pub(crate) fn keep_charged_once(memory: &Arc<Self>) {
        let memory = Arc::downgrade(memory);
        let spawned = std::thread::Builder::new()
            .name("cm-virtiofs-remap".into())
            .spawn(move || remap_while_alive(&memory, REMAP_EVERY));
        if let Err(error) = spawned {
            tracing::warn!(%error, "cannot start mapping guest memory afresh");
        }
    }

    /// Translates a guest physical range that lies entirely in one region.
    pub(crate) fn range_at_guest_phys(&self, address: u64, len: u64) -> Option<GuestRange> {
        let (region, offset) = self.locate(address, |region| region.guest_phys_addr)?;
        self.whole_range(region, offset, len)
    }

    /// Translates a range in the frontend's address space that lies entirely in one region.
    pub(crate) fn range_at_user(&self, address: u64, len: u64) -> Option<GuestRange> {
        let (region, offset) = self.locate(address, |region| region.userspace_addr)?;
        self.whole_range(region, offset, len)
    }

    /// Translates a guest physical range, splitting it where it crosses into another region.
    /// Returns false if any part of it is not mapped.
    pub(crate) fn split_guest_phys(
        &self,
        mut address: u64,
        mut len: u64,
        out: &mut Vec<GuestRange>,
    ) -> bool {
        while len > 0 {
            let Some((region, offset)) = self.locate(address, |region| region.guest_phys_addr)
            else {
                return false;
            };
            let available = self.regions[region].size - offset;
            let taken = usize::try_from(len).map_or(available, |wanted| wanted.min(available));
            out.push(GuestRange {
                region,
                offset,
                len: taken,
            });
            let taken = taken as u64;
            len -= taken;
            match address.checked_add(taken) {
                Some(next) => address = next,
                None => return len == 0,
            }
        }
        true
    }

    fn locate(
        &self,
        address: u64,
        start_of: impl Fn(&MappedRegion) -> u64,
    ) -> Option<(usize, usize)> {
        self.regions.iter().enumerate().find_map(|(index, region)| {
            let offset = usize::try_from(address.checked_sub(start_of(region))?).ok()?;
            (offset < region.size).then_some((index, offset))
        })
    }

    fn whole_range(&self, region: usize, offset: usize, len: u64) -> Option<GuestRange> {
        let len = usize::try_from(len).ok()?;
        (len <= self.regions[region].size - offset).then_some(GuestRange {
            region,
            offset,
            len,
        })
    }

    fn pointer(
        &self,
        range: GuestRange,
        at: usize,
        len: usize,
    ) -> Result<*mut u8, GuestAccessError> {
        let out_of_bounds = GuestAccessError::OutOfBounds;
        let end = at.checked_add(len).ok_or(out_of_bounds)?;
        if end > range.len {
            return Err(out_of_bounds);
        }
        let region = self.regions.get(range.region).ok_or(out_of_bounds)?;
        let offset = range.offset.checked_add(at).ok_or(out_of_bounds)?;
        let region_end = offset.checked_add(len).ok_or(out_of_bounds)?;
        if region_end > region.size {
            return Err(out_of_bounds);
        }
        // SAFETY: `offset + len` is within the region, which is entirely mapped.
        Ok(unsafe { region.start.as_ptr().add(offset) })
    }

    fn aligned_pointer<T>(&self, range: GuestRange, at: usize) -> Result<*mut T, GuestAccessError> {
        let pointer = self.pointer(range, at, size_of::<T>())?.cast::<T>();
        if pointer.is_aligned() {
            Ok(pointer)
        } else {
            Err(GuestAccessError::Misaligned)
        }
    }

    /// Whether the host address of `range` is a multiple of `alignment`.
    pub(crate) fn is_aligned(&self, range: GuestRange, alignment: usize) -> bool {
        self.pointer(range, 0, range.len)
            .is_ok_and(|pointer| pointer.align_offset(alignment) == 0)
    }

    pub(crate) fn read_u16(&self, range: GuestRange, at: usize) -> Result<u16, GuestAccessError> {
        let pointer = self.aligned_pointer::<u16>(range, at)?;
        // SAFETY: the pointer is in bounds and aligned, and the mapping outlives `self`.
        Ok(u16::from_le(unsafe { pointer.read_volatile() }))
    }

    pub(crate) fn write_u16(
        &self,
        range: GuestRange,
        at: usize,
        value: u16,
    ) -> Result<(), GuestAccessError> {
        let pointer = self.aligned_pointer::<u16>(range, at)?;
        // SAFETY: the pointer is in bounds and aligned, and the mapping outlives `self`.
        unsafe { pointer.write_volatile(value.to_le()) };
        Ok(())
    }

    pub(crate) fn write_u32(
        &self,
        range: GuestRange,
        at: usize,
        value: u32,
    ) -> Result<(), GuestAccessError> {
        let pointer = self.aligned_pointer::<u32>(range, at)?;
        // SAFETY: the pointer is in bounds and aligned, and the mapping outlives `self`.
        unsafe { pointer.write_volatile(value.to_le()) };
        Ok(())
    }

    pub(crate) fn read_bytes(
        &self,
        range: GuestRange,
        at: usize,
        out: &mut [u8],
    ) -> Result<(), GuestAccessError> {
        let source = self.pointer(range, at, out.len())?;
        // SAFETY: `source` is valid for `out.len()` bytes, and `out` is ordinary memory that
        // cannot overlap a guest mapping.
        unsafe { copy_from_guest(source, out.as_mut_ptr(), out.len()) };
        Ok(())
    }

    pub(crate) fn write_bytes(
        &self,
        range: GuestRange,
        at: usize,
        bytes: &[u8],
    ) -> Result<(), GuestAccessError> {
        let target = self.pointer(range, at, bytes.len())?;
        // SAFETY: as in `read_bytes`, with the direction reversed.
        unsafe { copy_to_guest(bytes.as_ptr(), target, bytes.len()) };
        Ok(())
    }

    /// One `preadv` into `targets`, using at most `IOV_MAX` of them.
    pub(crate) fn read_file_into(
        &self,
        file: BorrowedFd<'_>,
        offset: libc::off_t,
        targets: &[GuestRange],
    ) -> io::Result<usize> {
        let iovecs = self.iovecs(targets)?;
        let count = iovec_count(&iovecs)?;
        // SAFETY: each iovec lies inside a mapping that `self` keeps alive during the call, and
        // the kernel copies into it without creating any Rust reference.
        let result = unsafe { libc::preadv(file.as_raw_fd(), iovecs.as_ptr(), count, offset) };
        usize::try_from(result).map_err(|_| io::Error::last_os_error())
    }

    /// One `pwritev` from `sources`, using at most `IOV_MAX` of them.
    pub(crate) fn write_file_from(
        &self,
        file: BorrowedFd<'_>,
        offset: libc::off_t,
        sources: &[GuestRange],
    ) -> io::Result<usize> {
        let iovecs = self.iovecs(sources)?;
        let count = iovec_count(&iovecs)?;
        // SAFETY: as in `read_file_into`; here the kernel only reads from the iovecs.
        let result = unsafe { libc::pwritev(file.as_raw_fd(), iovecs.as_ptr(), count, offset) };
        usize::try_from(result).map_err(|_| io::Error::last_os_error())
    }

    fn iovecs(&self, ranges: &[GuestRange]) -> io::Result<Vec<libc::iovec>> {
        ranges
            .iter()
            .take(MAX_IOVECS)
            .map(|range| {
                let base = self
                    .pointer(*range, 0, range.len)
                    .map_err(io::Error::other)?;
                Ok(libc::iovec {
                    iov_base: base.cast(),
                    iov_len: range.len,
                })
            })
            .collect()
    }
}

fn iovec_count(iovecs: &[libc::iovec]) -> io::Result<libc::c_int> {
    libc::c_int::try_from(iovecs.len()).map_err(io::Error::other)
}

/// Copies with volatile reads, in words where it can: the guest may be writing at the same time.
///
/// # Safety
/// `source` must be valid for reads and `target` for writes of `len` bytes, without overlap.
unsafe fn copy_from_guest(mut source: *const u8, mut target: *mut u8, mut len: usize) {
    // SAFETY: the caller guarantees both pointers for `len` bytes; each step advances them
    // together and only while bytes remain.
    unsafe {
        while len > 0 && !source.cast::<u64>().is_aligned() {
            target.write(source.read_volatile());
            source = source.add(1);
            target = target.add(1);
            len -= 1;
        }
        while len >= size_of::<u64>() {
            let word = source.cast::<u64>().read_volatile();
            target.cast::<u64>().write_unaligned(word);
            source = source.add(size_of::<u64>());
            target = target.add(size_of::<u64>());
            len -= size_of::<u64>();
        }
        while len > 0 {
            target.write(source.read_volatile());
            source = source.add(1);
            target = target.add(1);
            len -= 1;
        }
    }
}

/// The mirror image of [`copy_from_guest`].
///
/// # Safety
/// `source` must be valid for reads and `target` for writes of `len` bytes, without overlap.
unsafe fn copy_to_guest(mut source: *const u8, mut target: *mut u8, mut len: usize) {
    // SAFETY: as in `copy_from_guest`.
    unsafe {
        while len > 0 && !target.cast::<u64>().is_aligned() {
            target.write_volatile(source.read());
            source = source.add(1);
            target = target.add(1);
            len -= 1;
        }
        while len >= size_of::<u64>() {
            let word = source.cast::<u64>().read_unaligned();
            target.cast::<u64>().write_volatile(word);
            source = source.add(size_of::<u64>());
            target = target.add(size_of::<u64>());
            len -= size_of::<u64>();
        }
        while len > 0 {
            target.write_volatile(source.read());
            source = source.add(1);
            target = target.add(1);
            len -= 1;
        }
    }
}

#[cfg(test)]
impl GuestMemory {
    /// Maps anonymous memory, one region per `(guest address, user address, size)`.
    pub(crate) fn anonymous(regions: &[(u64, u64, usize)]) -> Self {
        let regions = regions
            .iter()
            .map(|&(guest, user, size)| MappedRegion::anonymous(guest, user, size))
            .collect();
        Self { regions }
    }
}

fn remap_while_alive(memory: &Weak<GuestMemory>, every: Duration) {
    loop {
        std::thread::sleep(every);
        let Some(memory) = memory.upgrade() else {
            return;
        };
        if let Err(error) = memory.remap() {
            tracing::error!(%error, "cannot map guest memory afresh");
            std::process::abort();
        }
    }
}

#[cfg(test)]
#[path = "guest_memory_tests.rs"]
mod tests;
