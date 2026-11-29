# Windows OVMF firmware

The Windows build runs each account's Linux in QEMU with WHPX and the x86_64 OVMF firmware
`linux/qemu/share/edk2-x86_64-code.fd`. The stock file from QEMU (edk2-stable202408, built by
QEMU commit `065e2ecf`) rewrites `ConOut`, `ConIn`, `ErrOut` and `BootOrder` on every boot: its
platform boot manager registers COM2, the debug agent UART, the ramfb display and a "Grub
Bootloader" boot option unconditionally, and the console connection then deletes the ones that
are absent. That is about 4.9 KB per boot in the 256 KB variable store. When the store fills
(about 50 boots), the firmware reclaims it before any console output, which takes about 150 s
under WHPX and used to exceed the daemon's 60 s boot deadline. The macOS ArmVirt firmware does
not register these and is unchanged.

This folder rebuilds the same firmware with one patch,
`patches/0001-OvmfPkg-register-only-present-consoles-and-grub.patch`, which changes only
`OvmfPkg/Library/PlatformBootManagerLib`:

- COM2 is registered only when a 16550 UART answers at 0x2F8 (the scratch register test
  `PciSioSerialDxe` also uses);
- hardware vendor console paths in `gPlatformConsole` (the debug agent UART and ramfb) are added
  only when a handle provides them (`LocateDevicePath`);
- the "Grub Bootloader" option is registered only when the firmware volume contains GRUB.

Nothing else changes: same edk2 commit, QEMU's own `edk2-build.config` and `edk2-build.py`
(`[build.ovmf.x86_64]`, `[opts.common]`), the same code size and a byte-identical variable store
template, so every existing account's `uefi-vars.fd` keeps working without migration. The
firmware version string is `edk2-stable202408-claude-manager.1`; accounts present their own BIOS
strings through SMBIOS type 0 anyway.

## Build

`source-lock.json` pins the edk2 commit, every submodule commit, QEMU's two build files (git
blob and SHA-256) and the patch hash. `build.sh` checks all of them, refuses anything that
differs, builds, and checks the output size and variable store template against the stock
firmware. Run it in a disposable x86_64 Debian or Ubuntu Linux, never on a real account:

```sh
sudo apt-get install -y build-essential uuid-dev nasm acpica-tools python3 git ca-certificates
scripts/firmware/ovmf/build.sh ~/ovmf-work ~/ovmf-out
```

`~/ovmf-out` then holds `edk2-x86_64-code.fd`, `edk2-x86_64-code.fd.licenses.txt` (edk2,
OpenSSL, MbedTLS, Brotli, Oniguruma, libfdt and MIPI SyS-T notices) and `receipt.json` with
every source and output hash and the toolchain versions. Copy the two files to
`target/firmware/ovmf/` on the packaging Mac; `scripts/windows/package.py` refuses to package
unless their SHA-256 values match `firmware-lock.json`, then replaces the stock firmware in the
runtime stage and ships the notices next to it.

## Shipped build and reproducibility

`firmware-lock.json` records the shipped files (code SHA-256 `e18318c6…c333`, notices
`fc19b4b3…2265`), the `source-lock.json` hash they came from, the toolchain (Debian 13, GCC
14.2.0, NASM 2.16.03, iasl 20250404, Python 3.13.5) and the work directory. QEMU's recipe builds
the DEBUG target, whose assertion messages embed absolute source paths, so the hash is the same
only for the same work directory and toolchain: two clean builds in `/home/samuel/ovmf-work`
produced identical files, while a build in another directory differed. To reproduce the shipped
hash, build in that directory with those package versions. With the patched firmware a boot
writes 72 bytes (`MTC`) to the variable store, against 4,902 bytes with the stock file, measured
over 11 boots of a VM with the product's device layout; a real account boot adds shim's 98-byte
`SbatLevel`, 170 bytes in all. A store that runs low is still reclaimed normally (149 s under
WHPX, all variables kept).

The `UnitTestFrameworkPkg/Library/SubhookLib/subhook` submodule is skipped: its upstream
repository was removed and only host-based unit tests use it.
