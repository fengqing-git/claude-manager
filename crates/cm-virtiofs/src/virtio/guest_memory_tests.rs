use std::io::Write;
use std::os::fd::AsFd;

use super::*;
use crate::virtio::guest_mapping::{MapError, RegionLayout};

const GUEST: u64 = 0x4000_0000;
const USER: u64 = 0x7000_0000_0000;
const PAGE: usize = 16 * 1024;

fn one_region() -> GuestMemory {
    GuestMemory::anonymous(&[(GUEST, USER, PAGE)])
}

fn file_of(len: u64) -> OwnedFd {
    let file = tempfile::tempfile().unwrap();
    file.set_len(len).unwrap();
    file.into()
}

fn layout(guest: u64, size: u64, user: u64, offset: u64) -> RegionLayout {
    RegionLayout {
        guest_phys_addr: guest,
        size,
        userspace_addr: user,
        mmap_offset: offset,
    }
}

#[test]
fn translates_addresses_only_inside_a_region() {
    let memory = one_region();
    let size = PAGE as u64;
    assert!(memory.range_at_guest_phys(GUEST, size).is_some());
    assert!(memory.range_at_guest_phys(GUEST + size - 1, 1).is_some());
    assert_eq!(memory.range_at_guest_phys(GUEST, size + 1), None);
    assert_eq!(memory.range_at_guest_phys(GUEST - 1, 1), None);
    assert_eq!(memory.range_at_guest_phys(GUEST + size, 1), None);
    assert_eq!(memory.range_at_guest_phys(u64::MAX, u64::MAX), None);
    assert!(memory.range_at_user(USER, size).is_some());
    assert_eq!(memory.range_at_user(GUEST, 1), None);
}

#[test]
fn splits_a_range_across_adjacent_regions_and_rejects_holes() {
    let memory = GuestMemory::anonymous(&[
        (GUEST, USER, PAGE),
        (GUEST + PAGE as u64, USER + 0x10_0000, PAGE),
        (GUEST + 3 * PAGE as u64, USER + 0x20_0000, PAGE),
    ]);
    let mut ranges = Vec::new();
    assert!(memory.split_guest_phys(GUEST + PAGE as u64 - 4, 8, &mut ranges));
    assert_eq!(ranges.iter().map(|r| r.len()).collect::<Vec<_>>(), [4, 4]);

    ranges.clear();
    assert!(!memory.split_guest_phys(GUEST, 3 * PAGE as u64, &mut ranges));

    ranges.clear();
    assert!(!memory.split_guest_phys(u64::MAX, 2, &mut ranges));
    assert!(ranges.is_empty());
}

#[test]
fn accessors_check_bounds_and_alignment() {
    let memory = one_region();
    let range = memory.range_at_guest_phys(GUEST, 16).unwrap();
    memory.write_u16(range, 14, 0xABCD).unwrap();
    assert_eq!(memory.read_u16(range, 14), Ok(0xABCD));
    assert_eq!(
        memory.read_u16(range, 15),
        Err(GuestAccessError::OutOfBounds)
    );
    assert_eq!(memory.read_u16(range, 1), Err(GuestAccessError::Misaligned));
    assert_eq!(
        memory.write_u32(range, 2, 1),
        Err(GuestAccessError::Misaligned)
    );
    assert_eq!(
        memory.read_u16(range, usize::MAX),
        Err(GuestAccessError::OutOfBounds)
    );
    let mut too_long = [0u8; 17];
    assert_eq!(
        memory.read_bytes(range, 0, &mut too_long),
        Err(GuestAccessError::OutOfBounds)
    );
    assert_eq!(
        memory.write_bytes(range, 1, &too_long[..16]),
        Err(GuestAccessError::OutOfBounds)
    );
}

#[test]
fn a_range_from_a_larger_memory_cannot_reach_outside_a_smaller_one() {
    let large = GuestMemory::anonymous(&[(GUEST, USER, 4 * PAGE)]);
    let small = one_region();
    let range = large.range_at_guest_phys(GUEST, 4 * PAGE as u64).unwrap();
    assert_eq!(
        small.read_bytes(range, PAGE, &mut [0u8; 1]),
        Err(GuestAccessError::OutOfBounds)
    );
}

#[test]
fn copies_preserve_bytes_at_every_alignment() {
    let memory = one_region();
    let source: Vec<u8> = (0..64).collect();
    for start in 0..9 {
        for len in [0, 1, 7, 8, 9, 31, 40] {
            let range = memory.range_at_guest_phys(GUEST, 128).unwrap();
            memory.write_bytes(range, 0, &[0xEE; 128]).unwrap();
            memory.write_bytes(range, start, &source[..len]).unwrap();
            let mut out = vec![0; len];
            memory.read_bytes(range, start, &mut out).unwrap();
            assert_eq!(out, source[..len]);
            let mut after = [0u8];
            memory.read_bytes(range, start + len, &mut after).unwrap();
            assert_eq!(after, [0xEE]);
        }
    }
}

#[test]
fn maps_a_file_honoring_an_unaligned_offset() {
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(&[0u8; 100]).unwrap();
    file.write_all(b"hello").unwrap();
    file.set_len(4 * PAGE as u64).unwrap();
    let table = [layout(GUEST, PAGE as u64, USER, 100)];
    let memory = GuestMemory::map(&table, vec![file.into()]).unwrap();
    let range = memory.range_at_user(USER, 5).unwrap();
    let mut out = [0u8; 5];
    memory.read_bytes(range, 0, &mut out).unwrap();
    assert_eq!(&out, b"hello");
    assert_eq!(memory.range_at_guest_phys(GUEST + PAGE as u64, 1), None);
}

#[test]
fn rejects_invalid_memory_tables() {
    let size = PAGE as u64;
    let map = |table: &[RegionLayout]| {
        let fds = table.iter().map(|_| file_of(4 * size)).collect();
        GuestMemory::map(table, fds).err().unwrap()
    };
    assert!(matches!(
        map(&[layout(GUEST, 0, USER, 0)]),
        MapError::InvalidRange { index: 0 }
    ));
    assert!(matches!(
        map(&[layout(u64::MAX - 1, size, USER, 0)]),
        MapError::InvalidRange { .. }
    ));
    assert!(matches!(
        map(&[layout(GUEST, size, u64::MAX - 1, 0)]),
        MapError::InvalidRange { .. }
    ));
    assert!(matches!(
        map(&[layout(GUEST, size, USER, u64::MAX - 1)]),
        MapError::InvalidRange { .. }
    ));
    assert!(matches!(
        map(&[layout(GUEST, 8 * size, USER, 0)]),
        MapError::FileTooSmall { .. }
    ));
    assert!(matches!(
        map(&[
            layout(GUEST, size, USER, 0),
            layout(GUEST + size - 1, size, USER + 0x10_0000, 0),
        ]),
        MapError::Overlap
    ));
    assert!(matches!(
        map(&[
            layout(GUEST, size, USER, 0),
            layout(GUEST + 0x10_0000, size, USER + size - 1, 0),
        ]),
        MapError::Overlap
    ));
    assert!(matches!(
        GuestMemory::map(&[layout(GUEST, size, USER, 0)], Vec::new()),
        Err(MapError::DescriptorCount { .. })
    ));
}

#[test]
fn a_mapping_sees_file_writes_and_writes_through_to_the_file() {
    use std::os::unix::fs::FileExt;

    let file = tempfile::tempfile().unwrap();
    file.set_len(PAGE as u64).unwrap();
    let duplicate: OwnedFd = file.as_fd().try_clone_to_owned().unwrap();
    let table = [layout(GUEST, PAGE as u64, USER, 0)];
    let memory = GuestMemory::map(&table, vec![duplicate]).unwrap();
    let range = memory.range_at_guest_phys(GUEST, 16).unwrap();

    file.write_all_at(b"from file", 0).unwrap();
    let mut out = [0u8; 9];
    memory.read_bytes(range, 0, &mut out).unwrap();
    assert_eq!(&out, b"from file");

    memory.write_bytes(range, 0, b"from map!").unwrap();
    file.read_exact_at(&mut out, 0).unwrap();
    assert_eq!(&out, b"from map!");
}

fn file_backed(pages: usize) -> (std::fs::File, GuestMemory) {
    let file = tempfile::tempfile().unwrap();
    file.set_len((pages * PAGE) as u64).unwrap();
    let duplicate: OwnedFd = file.as_fd().try_clone_to_owned().unwrap();
    let table = [layout(GUEST, (pages * PAGE) as u64, USER, 0)];
    (file, GuestMemory::map(&table, vec![duplicate]).unwrap())
}

#[test]
fn mapping_afresh_keeps_the_memory_and_its_file() {
    use std::os::unix::fs::FileExt;

    let (file, memory) = file_backed(4);
    let whole = memory
        .range_at_guest_phys(GUEST, (4 * PAGE) as u64)
        .unwrap();
    let pattern: Vec<u8> = (0..4 * PAGE).map(|i| (i % 251) as u8).collect();
    memory.write_bytes(whole, 0, &pattern).unwrap();
    // One page per slice, so every slice boundary is crossed.
    memory.regions[0].remap_in_slices(PAGE).unwrap();
    memory.remap().unwrap();
    let mut out = vec![0u8; 4 * PAGE];
    memory.read_bytes(whole, 0, &mut out).unwrap();
    assert_eq!(out, pattern);

    file.write_all_at(b"from file", (2 * PAGE) as u64).unwrap();
    let mut seen = [0u8; 9];
    memory.read_bytes(whole, 2 * PAGE, &mut seen).unwrap();
    assert_eq!(&seen, b"from file");
    memory.write_bytes(whole, 3 * PAGE, b"to file").unwrap();
    let mut back = [0u8; 7];
    file.read_exact_at(&mut back, (3 * PAGE) as u64).unwrap();
    assert_eq!(&back, b"to file");
}

/// Guest RAM as QEMU's `memory-backend-shm` makes it on the Mac: a POSIX shared memory object.
#[cfg(target_os = "macos")]
fn shared_memory_backed(pages: usize) -> (OwnedFd, GuestMemory) {
    use std::ffi::CString;
    use std::os::fd::FromRawFd;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let name = format!(
        "/cmvfs-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let name = CString::new(name).unwrap();
    let flags = libc::O_RDWR | libc::O_CREAT | libc::O_EXCL;
    // SAFETY: `name` is a valid C string; the descriptor is owned right below.
    let raw = unsafe { libc::shm_open(name.as_ptr(), flags, 0o600 as libc::c_uint) };
    assert!(raw >= 0, "shm_open: {}", io::Error::last_os_error());
    // SAFETY: as above; the object stays alive through its descriptor.
    unsafe { libc::shm_unlink(name.as_ptr()) };
    // SAFETY: `raw` is a fresh descriptor nothing else owns.
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    std::fs::File::from(fd.try_clone().unwrap())
        .set_len((pages * PAGE) as u64)
        .unwrap();
    let table = [layout(GUEST, (pages * PAGE) as u64, USER, 0)];
    let memory = GuestMemory::map(&table, vec![fd.try_clone().unwrap()]).unwrap();
    (fd, memory)
}

fn keeps_working_while_mapped_afresh(memory: GuestMemory, pages: usize, remaps: usize) {
    let memory = Arc::new(memory);
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let worker = {
        let (memory, stop) = (Arc::clone(&memory), Arc::clone(&stop));
        std::thread::spawn(move || {
            let whole = memory
                .range_at_guest_phys(GUEST, (pages * PAGE) as u64)
                .unwrap();
            let mut round = 0u8;
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                round = round.wrapping_add(1);
                let block = vec![round; pages * PAGE];
                memory.write_bytes(whole, 0, &block).unwrap();
                let mut out = vec![0u8; pages * PAGE];
                memory.read_bytes(whole, 0, &mut out).unwrap();
                assert!(
                    out.iter().all(|byte| *byte == round),
                    "round {round} read back wrong"
                );
            }
        })
    };
    for _ in 0..remaps {
        memory.regions[0].remap_in_slices(PAGE).unwrap();
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    worker.join().unwrap();
}

#[test]
fn other_threads_keep_using_the_memory_while_it_is_mapped_afresh() {
    let (_file, memory) = file_backed(8);
    keeps_working_while_mapped_afresh(memory, 8, 200);
}

/// `mmap(MAP_FIXED)` of a shared memory object first reserves the range with no access and maps
/// the object over it only after the map lock was dropped, so a thread touching it in between
/// died of SIGBUS, as a user reported.
#[cfg(target_os = "macos")]
#[test]
fn other_threads_keep_using_shared_memory_while_it_is_mapped_afresh() {
    let (_object, memory) = shared_memory_backed(8);
    keeps_working_while_mapped_afresh(memory, 8, 2000);
}

#[cfg(target_os = "macos")]
#[test]
fn mapping_shared_memory_afresh_keeps_it_shared() {
    let (object, memory) = shared_memory_backed(4);
    let whole = memory
        .range_at_guest_phys(GUEST, (4 * PAGE) as u64)
        .unwrap();
    let pattern: Vec<u8> = (0..4 * PAGE).map(|i| (i % 251) as u8).collect();
    memory.write_bytes(whole, 0, &pattern).unwrap();
    memory.regions[0].remap_in_slices(PAGE).unwrap();
    memory.remap().unwrap();
    let mut out = vec![0u8; 4 * PAGE];
    memory.read_bytes(whole, 0, &mut out).unwrap();
    assert_eq!(out, pattern);

    // A second mapping of the object stands in for QEMU's and the hypervisor's view.
    let table = [layout(GUEST, (4 * PAGE) as u64, USER, 0)];
    let other = GuestMemory::map(&table, vec![object]).unwrap();
    let other_whole = other.range_at_guest_phys(GUEST, (4 * PAGE) as u64).unwrap();
    other.write_bytes(other_whole, PAGE, b"from QEMU").unwrap();
    let mut seen = [0u8; 9];
    memory.read_bytes(whole, PAGE, &mut seen).unwrap();
    assert_eq!(&seen, b"from QEMU");
    memory.write_bytes(whole, 3 * PAGE, b"to QEMU").unwrap();
    memory.remap().unwrap();
    let mut back = [0u8; 7];
    other.read_bytes(other_whole, 3 * PAGE, &mut back).unwrap();
    assert_eq!(&back, b"to QEMU");
}

#[test]
fn anonymous_memory_has_nothing_to_map_afresh() {
    let memory = one_region();
    memory.remap().unwrap();
}

#[test]
fn the_remap_thread_ends_with_its_table() {
    let (_file, memory) = file_backed(1);
    let memory = Arc::new(memory);
    let weak = Arc::downgrade(&memory);
    let thread = std::thread::spawn(move || remap_while_alive(&weak, Duration::from_millis(5)));
    std::thread::sleep(Duration::from_millis(30));
    assert!(!thread.is_finished(), "it maps while the table lives");
    drop(memory);
    let started = std::time::Instant::now();
    while !thread.is_finished() {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "it ends once the table is gone"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    thread.join().unwrap();
}
