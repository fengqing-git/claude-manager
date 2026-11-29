# macOS QEMU patches

These patches apply to the QEMU commit in `../qemu-lock.json` and are copied
into the app's QEMU license directory. `../build-qemu.sh` includes every patch
in its build stamp, so changes require rebuilding the QEMU binary.

- `0001-vhost-user-kick-on-pipes.patch` allows the optional vhost-user kick to
  fail with `EBADF` when the notifier is the read end of a pipe on macOS.
- `0002-macos-shareable-framebuffer-shm.patch` uses `qemu_shm_alloc()` for
  shareable framebuffer images on macOS. Upstream otherwise falls back to a
  temporary file because Linux `memfd_create()` is unavailable. Guest
  `RESOURCE_CREATE_2D` requests would then fail inside the VM sandbox.
- `0003-macos-discard-guest-ram.patch` lets virtio-balloon free page reporting
  return guest memory on macOS. Guest RAM is `memory-backend-shm`, so upstream
  asks for `fallocate(PUNCH_HOLE)`, which macOS lacks, and every report fails.
  The patch uses `MADV_FREE` followed by `MADV_FREE_REUSABLE` instead, through
  a short-lived mapping (macOS only applies the advice to pages a process has
  mapped, and HVF maps guest RAM by itself), and a main-loop timer returns
  pages the guest dirties again with `MADV_FREE_REUSE`. The given-back range
  also leaves QEMU's own page tables (`mprotect` to none and back): macOS
  charges a page once per mapping, so a page QEMU wrote by DMA and the guest
  used again later counted twice.
- `0004-macos-charge-guest-ram-once.patch` does the same for guest memory the
  guest keeps: every 10 s a main-loop timer maps each shared, writable RAM
  block afresh over itself (`mach_vm_remap()` onto its own range, 64 MiB at a
  time), so QEMU's own page tables only hold what it touched since. Pages
  QEMU wrote by DMA and Linux keeps as page cache otherwise counted twice for
  as long as the VM ran: on a 4 GiB guest Activity Monitor showed 2.9 GB for
  1.94 GB of dirty memory. `mach_vm_remap()` swaps the map entries under one
  hold of the map lock, so a block I/O worker touching the range meanwhile
  waits instead of faulting. `mmap(MAP_FIXED)` of the descriptor, used until
  0.1.39, cannot: for POSIX shared memory it reserves the range with no access
  first and maps the object over it after dropping the lock. The shared object
  and the mappings of HVF and the vhost-user back-end stay as they are.
- `0005-macos-release-hvf-entries.patch` unmaps each range virtio-balloon gives
  back from the hypervisor and maps it again at once. macOS leaves a marker in
  every page table that mapped a page it compressed, and keeps charging the
  page through it; the discard drops the compressed copy but not HVF's marker,
  so memory Linux freed after macOS had compressed it stayed on QEMU's
  footprint (768 MiB compressed under host pressure, then freed: 889 MB
  footprint for 507 MB dirty, 505 for 502 with the patch). A protection change
  keeps the markers; only an unmap removes them. The guest leaves a reported
  range alone until the report completes, and its next touch maps the page in
  again.

The framebuffer patch uses the same POSIX shared memory allocator as
`memory-backend-shm`: a mode-0, exclusive `/qemu-<pid>-shm-<sequence>` object
whose name is immediately unlinked. The existing sandbox already permits
these objects. The image owns its descriptor and shared mapping until its
existing destruction callback unmaps the allocation and closes the descriptor.
An allocation or mapping error fails without falling back to a temporary file.
Other host platforms and all sandbox permissions remain unchanged.

The current Debian cloud kernel has no VirtIO GPU or USB drivers. Its accepted
scope is GPU/xHCI PCI enumeration; guest DRM, USB HID and EDID remain unavailable.
The framebuffer allocator is covered separately by the sandbox allocation probe,
which does not establish that guest rendering works.

The discard patch keeps the shared object intact: macOS cannot free pages of
POSIX shared memory from user space, so resident pages stay until the kernel
needs memory, then go without compression or swap. Compressed copies
are dropped at once and the pages stop counting toward QEMU's footprint. A
later write through any mapping (QEMU, the vhost-user back-end or HVF) marks
the page dirty again, so the kernel keeps its contents, but macOS does not
charge it to QEMU again: the timer checks at most 2048 given-back pages every
500 ms with `mincore()` and calls `MADV_FREE_REUSE` for the dirty ones, so
the footprint stays true within about a minute. After a QEMU update,
check that `ram_block_discard_range()` still has no other caller in this build
that needs discarded memory to read as zero (virtio-mem, postcopy), boot a
guest with `-device virtio-balloon-pci,free-page-reporting=on`, and confirm
that QEMU's physical footprint drops within seconds after Linux frees a few
GiB, that it rises again when the guest reuses that memory, and that reused
memory still verifies (`e2e memory`, docs/instance.md). Also check that
memory QEMU wrote by DMA, freed and reused by a guest program is charged once:
read a 2.4 GiB file in the guest, delete it, drop caches, then hold 2.4 GiB of
program memory; the footprint should stay near 3 GB, not reach 5 GB. With 1.5 GiB of
files cached in the guest the footprint should stay near the dirty memory
(`e2e charge`). Memory macOS compressed and Linux then freed should leave the
footprint too: hold 768 MiB of guest program memory, take enough host memory
that macOS compresses about half of it, release it, end the guest program,
and compare the footprint with `footprint --vmObjectDirty` (docs/instance.md).

After updating QEMU, verify patch application and rebuild with
`scripts/macos/build-qemu.sh <target>`. Check the resulting binary's
`-device help` for `virtio-gpu-pci`, then boot a Linux guest through
`cm-vmhelper` with its normal sandbox. Inspect the guest's `/sys/class/drm`,
EDID, and kernel log using a guest kernel with the required drivers; require a successful framebuffer resource allocation
and usable DRM framebuffer. A paused QEMU or successful PCI enumeration alone
does not exercise image allocation. Also retain the sandbox probe that rejects
ordinary temporary files and validate repeated framebuffer allocation/free,
including allocation and mapping failures.
