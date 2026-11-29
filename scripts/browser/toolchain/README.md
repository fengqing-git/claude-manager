# Apple Metal compiler component

The native Chromium ANGLE build requires a real Metal compiler and `metallib`.
Xcode 27.1 initially provided only a shim on this host. The read-only command
below reports the component and managed storage state without downloading it:

```sh
python3 -B scripts/browser/toolchain/export_metal.py
```

`--download` requests Apple's official
`xcodebuild -downloadComponent MetalToolchain -exportPath <owned-directory>`.
It retains the exported bundle, before/after component queries, SHA-256 hashes,
logs and the existing 70 GiB task / 37 GiB free-space guard. It does not issue
`-importComponent`, `xcode-select`, `sudo`, or any deletion command.

**Export does not guarantee an unchanged system.** On the real 2026-10-25 run,
Apple's downloader changed `showComponent` from `uninstalled` to `installed` and
registered the cryptographically managed toolchain under the system cryptex
mount. The raw receipt preserves this observed effect even though no explicit
import was requested. `xcrun metal --version` then reported
`32023.921 (metalfe-32023.921.6)`; asset build `27A266a`.

The recorded bundle is under
`target/browser-engine/toolchain-assets/59f12707a612418bbb70b555c1baa788/`.
Its 907,281,108-byte DMG has SHA-256
`a65917c1ca025fba268ceddc3f99028386d87b8c190ccd420cdad28d7f519ff8`.
The metadata and trust assets are retained alongside it. No compiler assets are
downloaded from third-party mirrors, and no pre-existing component is deleted.

The command line is documented by the local `xcodebuild -help` and
[Apple's component guide](https://developer.apple.com/documentation/xcode/downloading-and-installing-additional-xcode-components).
