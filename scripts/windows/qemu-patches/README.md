# Windows QEMU patches

These patches apply to the QEMU commit in `../qemu-build-lock.json`.
`../build-qemu.sh` includes every patch in its build stamp and copies them into
the program's `licenses/patches/`, which `package.py` installs in
`linux/qemu/licenses/`.

- `0001-windows-discard-guest-ram.patch` lets virtio-balloon free page reporting
  return guest memory to Windows. Upstream has no RAM discard on Windows
  (`ram_block_discard_shared_range()` only knows `madvise()` and
  `fallocate()`), so every report fails with "MADVISE not available" and
  nothing is returned.
- `0002-windows-refill-given-back-guest-ram.patch` also unmaps each given-back
  range from the partition, and refills the 2 MiB around the guest's first
  touch with one `WHvAdviseGpaRange(Populate)` call on the memory access exit
  that touch causes. Reusing given-back memory then costs about 0.2 s per GiB
  instead of 15-19 s, so Linux can report free pages while the account is in
  use (`cm_vm::MemoryReturn::Always`), as on macOS, wherever Windows offers what
  the patch needs (not Windows 10). See "Refill in clusters".
- `0003-windows-claude-manager-version-info.patch` changes `version.rc`, the
  version information Task Manager lists the program by: "Claude Manager
  Sandbox", `OriginalFilename` `cm-sandbox.exe` (the name `package.py` installs
  it under), and the app's icon, which `../build-qemu.sh` copies from
  `apps/desktop/src-tauri/icons/icon.ico` to `pc-bios/claude-manager.ico` and
  to `licenses/patches/` (it is part of the stamp too). QEMU's version numbers,
  copyright and trademark notices stay; `Comments` says it is based on QEMU.
- `0004-windows-amd-cache-leaves.patch` adds CPUID 0x80000005 and 0x80000006
  to WHPX's CPUID exit list. Both still return the hypervisor's default
  result, unless the guest's vendor is AMD and a cache descriptor (L1D/L1I in
  0x80000005 ECX/EDX, L2/L3 in 0x80000006 ECX/EDX) is non-zero with a zero
  line size in bits 7:0: then QEMU's CPU model answers the whole leaf.
  Without TOPOEXT (`qemu64`) Linux builds its cache table from these leaves
  on AMD and divides by that line size, so such a host stopped the guest
  with "Oops: divide error" in `cpuid4_cache_lookup_regs()` (issue #3, Ryzen
  7 7840H, Windows build 26300). See `docs/windows/BUILD.md`, "AMD cache
  leaves".
- `0005-windows-whpx-nested-virt-non-fatal.patch` is upstream QEMU commit
  1ef95675a414 ("whpx: i386: make nested virtualisation init failure
  non-fatal", merged after 11.1.0), unchanged. With the kernel irqchip, QEMU
  11.1 turns on nested virtualization whenever WHPX reports
  `NestedVirtSupport`, and exits if `WHvSetPartitionProperty()` refuses it.
  Windows 11 23H2 with Hyper-V and VBS on refused it with
  `WHV_E_UNKNOWN_PROPERTY` (0x80370302), so the account's Linux never
  started (issue #10). The failure is now a warning and QEMU carries on
  without nested virtualization. See `docs/windows/BUILD.md`, "Nested
  virtualization refused".

## Why DiscardVirtualMemory

Guest RAM on Windows is one private `VirtualAlloc(MEM_COMMIT)` allocation per
RAM block (`qemu_anon_ram_alloc()`), mapped into the WHPX partition with
`WHvMapGpaRange()`. WHPX does not pin that memory (pinning is a separate,
optional `WHvAdviseGpaRange()` call), so Windows can already take its pages
away by trimming or paging, and the partition faults them back in through the
same mapping. `DiscardVirtualMemory()` uses that path: it frees the physical
pages at once and keeps the range committed. Nothing is unmapped or remapped,
no vCPU has to stop, and a later fault can never fail for lack of commit.

The alternatives were rejected:

- `VirtualFree(MEM_DECOMMIT)` would also release the commit charge, but then a
  guest access, or a device access by QEMU itself, would hit memory that does
  not exist. Every discarded range would have to be unmapped from the partition
  and re-committed and re-mapped from WHPX memory-access exits and from an
  access-violation handler for QEMU's own threads, and a re-commit can fail when
  Windows reaches its commit limit, which would leave the guest with no way to
  continue. Decommitting and re-committing at once frees the pages too but
  keeps the commit, so it is only a slower `DiscardVirtualMemory()`.
- `OfferVirtualMemory()` makes the pages inaccessible until
  `ReclaimVirtualMemory()`, which has the same access problem.
- `VirtualAlloc(MEM_RESET)` only lets Windows drop the pages later, and
  `VirtualUnlock()` tricks only trim them to the standby list.

The cost is that the VM keeps counting against the commit limit at its full
size, exactly as before the patch. A discarded page reads back as zero or with
its old contents, which a balloon allows: the guest only gives up pages it no
longer needs, and QEMU skips free page reporting when the guest wants freed
pages to keep a poison value. A failure is reported once, not per report.

## Test results

Windows 11 build 28000, Core Ultra 9 285H, 64 GB RAM plus a 4 GB page file
(commit limit 67.6 GiB). Throwaway Debian 13 genericcloud guest (kernel
6.12.117+deb13-cloud-amd64, `virtio_balloon` loaded automatically,
`page_reporting_order` 9 = 2 MiB), 4 vCPUs, 4 GiB RAM, the broker's device set,
QEMU started by hand as an administrator rather than through the broker's
restricted token. Sampled every 250 ms with `GetProcessMemoryInfo()` and
`GetPerformanceInfo()`. The same sequence ran once with free page reporting
off and once on:

| | Reporting off | Reporting on |
| --- | --- | --- |
| Write 3 GiB the guest never touched | 50.8 s | 58.0 s |
| QEMU working set after the guest frees it | 3.52 GiB, stays | 3.44 GiB, then 2.99 (5 s), 1.49 (15 s), 0.48 (30 s) |
| Windows' available memory after that | 52.5 GiB | 55.5 GiB |
| QEMU private commit, the whole run | 4.13 GiB | 4.13 GiB |
| System commit, the whole run | 15.5 of 67.6 GiB | 15.5 of 67.6 GiB |
| 4 processes write 0.75 GiB each, 30 s later | 1.1–1.6 s | 14.4–14.5 s |
| Write, verify and free 1 GiB, 5 times, 15 s apart | 1.90 s each | 20.05 s each |
| SHA-256 of 2 GiB that stays allocated, 3 times | 40.1 s | 41.6 s |
| 1 GiB `O_DIRECT` disk round trips, verified per MiB | 2, no errors | 2, no errors |

With reporting on, 4,822 discards all succeeded and every allocation verified
after reusing discarded memory. The `O_DIRECT` round trips have QEMU read and
write the pages through its own mapping while the guest uses them through
WHPX, so a stale partition mapping would show up as errors there.

The cost is reuse. On this PC the first write to guest memory that is not
resident costs about 75 µs per 4 KiB page per vCPU (about 19 s per GiB on one
vCPU; 4 vCPUs in parallel scale almost linearly), with or without the patch:
stock QEMU pays it the first time the guest touches memory after boot. With
reporting on, memory the guest left free for more than about 2 seconds pays it
again. Memory the guest keeps, or frees and reuses within about 2 seconds, is
not affected. That is why Windows reported free pages only while the account was
quiet (`cm_vm::MemoryReturn::WhileIdle`, docs/instance.md) until patch 0002
made reuse cheap, and still does where that patch cannot work, as on Windows 10.

The build itself matches stock QEMU 11.1.0 (weilnetz build of 2026-08-11)
without the device: 59.7 s against 60.5 s for the first 3 GiB, 5.1 s against
5.0 s to write them again, 1.88 s against 1.90 s per 1 GiB cycle without
pauses, and the same start-up messages.

## Refill in clusters (0002)

The cost above is the hypervisor filling a missing page one 4 KiB fault at a
time. A standalone WHPX program on the same PC (one vCPU in flat protected
mode writing one byte per page of 512 MiB, `WHvGetVirtualProcessorCounters`
for the nested page faults; Windows 11 build 28000, memory integrity off)
measured:

| | 512 MiB | per GiB |
| --- | --- | --- |
| First touch of memory never used | 7.49 s (57 µs per page, 11 µs of it in the intercept) | 15.0 s |
| Touch again (resident) | 0.004 s | — |
| Touch after `DiscardVirtualMemory` | 7.48 s | 15.0 s |
| Discard, `WHvAdviseGpaRange(Populate)` (0.074 s, 6.8 GiB/s), touch | 0.003 s | 0.15 s with the populate |
| Discard, unmap in 128 KiB pieces, refill 128 KiB per exit | 0.575 s, 4,096 exits | 1.1 s |
| Discard, unmap in 128 KiB pieces, refill 2 MiB per exit | 0.114 s, 256 exits | 0.2 s |

Unmapping cost about 40 µs per 128 KiB piece (100 µs per 2 MiB), mapping
again and populating about 0.4 ms per 2 MiB cluster. The page counters stayed
at 4 KiB entries throughout (no 2 MiB SLAT entries), so the gain is the number
of faults, not their size.

So patch 0002, after a successful discard of a range aligned to 128 KiB:

- unmaps the range from the partition (`WHvUnmapGpaRange`) and records each
  128 KiB piece with QEMU's address for it;
- on a memory access exit with `GpaUnmapped` set for a recorded address, maps
  every recorded piece of the 2 MiB around it again (contiguous runs in one
  `WHvMapGpaRange` each) and populates them for writing, then runs the
  instruction again; any other address goes to the usual emulation, which is
  also what a vCPU gets when another one refilled the cluster first;
- before the memory listener maps or unmaps a section, maps that section's
  recorded pieces again, so the listener always finds a whole mapping.

QEMU's own view of guest RAM is never unmapped: device DMA keeps working, and
a range mapped again shows whatever QEMU wrote there meanwhile. Without
partial unmap support (`WHV_CAPABILITY_FEATURES.PartialUnmap`) or an exported
`WHvAdviseGpaRange` nothing is unmapped and memory is given back as before.
Windows 10's `WinHvPlatform.dll` has no `WHvAdviseGpaRange`, 22H2 included
(checked: 19041.6093, and 19044.7807 with its 29 exports). The daemon makes
the same check (`cm_platform::whpx_memory_features`) and there lets Linux give
memory back only while the account is quiet (`cm_vm::MemoryReturn::WhileIdle`).
A map that fails after an unmap aborts QEMU, since the guest could no longer
reach that memory.

## After updating QEMU

Drop patch 0005 once the locked commit contains upstream 1ef95675a414 (a
failure to turn on nested virtualization in `whpx_accel_init()` is then
already a warning).

Check that patch 0004 is still needed: whether upstream's WHPX CPUID exit
list now covers 0x80000005 and 0x80000006, and whether the CPU model still
lacks TOPOEXT. Check that the patch still applies, that `ram_block_discard_range()` has no new
caller in this build that needs discarded memory to read as zero, and rebuild
with `../build-qemu.sh <target>`. On a Windows PC, boot a guest with
`-device virtio-balloon-pci,free-page-reporting=on`, let Linux free a few GiB,
and confirm that QEMU's working set falls back within about 30 seconds while
its private commit stays, and that memory reused afterwards still verifies
(including through device DMA). Without the patch, the device must stay off
(`cm_runtime_service::linux_memory_policy`).
