# QEMU backend

Both platforms run Linux on QEMU and share the lifecycle (`lifecycle.rs`), QMP (`qmp.rs`) and the
serial management bridge (`bridge.rs`). They differ in how QEMU starts and how folders are shared.
`docs/vm.md` describes macOS; `docs/windows/BUILD.md` describes the Windows runtime.

| | macOS (`macos/`) | Windows (`backend.rs`, `broker.rs`, `process.rs`, `windows.rs`) |
|---|---|---|
| Machine | `virt`, `hvf`, `-cpu host` with optional allowlisted MIDR | `q35`, `whpx`, `qemu64` plus instruction sets and optional brand string |
| Started by | `cm-vmhelper`, in a Seatbelt sandbox | the signed `cm-runtime-service` broker, with a restricted token |
| Files and channels | inherited descriptors | verified paths, attributed loopback ports |
| Shared folders | virtio-fs through vhost-user (`cm-virtiofs`) | SFTP over the bridge, mounted with sshfs |

Both put supported parts of the account's hardware profile on the command line: SMBIOS types
0-4, 17 and 41 from `smbios.rs` (the daemon passes bare values over each launch protocol, and
both receivers validate them again), the root disk identity, and the NIC address. New profiles
persist an optional `presentation`: ARM CPU identity, modern VirtIO or VMXNET3 NIC, Intel or Red
Hat NVMe, VirtIO or Bochs display, and QEMU or NEC xHCI. Missing presentation preserves legacy
controllers. Device models repeat when their finite choices are exhausted; generated identities
remain separate. The current cloud kernel exposes graphics and USB controllers on PCI only.
The `type=0` entry clears QEMU's virtual-machine bit and claims UEFI.

Neither has a NAT, TAP or TCG fallback, and QEMU starts paused: QMP must confirm that before the
network stack is attached.

## Windows boundary

- Separate private loopback Ethernet and virtio-serial connections, attributed to the broker-owned
  QEMU PID and process creation identity. The broker restricts the Linux process to those two
  endpoints with WFP and owns the child Job.
- Verified QEMU and firmware handles remain pinned; the broker independently checks the complete
  installed release. Persistent files are `vm/disk.img`, `vm/seed.img`, `vm/uefi-vars.fd`, keys and
  account metadata.
- `SerialBridge` multiplexes independent SSH and filesystem streams. SFTP serves only selected roots
  with handle revalidation, read-only checks and revoked stale handles.
- Seed generation carries the pinned helper plus up to 64 hash-checked Debian packages on a 128 MiB
  FAT16 image. Installation uses only supplied packages (`apt-get --no-download`).

Primary references: [QEMU invocation](https://www.qemu.org/docs/master/system/invocation.html),
[WHPX](https://www.qemu.org/docs/master/system/whpx.html),
[QMP](https://www.qemu.org/docs/master/interop/qmp-spec.html),
[vhost-user](https://www.qemu.org/docs/master/interop/vhost-user.html).
