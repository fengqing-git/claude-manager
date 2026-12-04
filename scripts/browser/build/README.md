# Native Chromium compile gate

These tools modify only the previously prepared, owned checkout of one platform:
`target/browser-engine/<platform>/src`, or another direct child of
`target/browser-engine` selected with `--work-dir` (the Windows build host uses
`--work-dir w`). Every tool takes `--platform macos-arm64|windows-x64` and
defaults to the current host. They preserve the official Git pin, all applied
patches, per-file hashes, command logs and receipts in `<work>/native-build/`.
Source preparation provenance, including the explicitly non-Git-verified official
WebRTC archive substitution, remains in the preparation receipt.

The patch layers are applied in this order:

1. `build/apply_patches.py`: the network, fingerprint and bootstrap groups.
2. `product_patch.py --platform <platform> --apply`: every product layer
   (control session and close, regional, geolocation, common/device/rendering/
   screen/canvas/media/canvas-transfer fingerprint layers, and the managed proxy
   layer: no host proxy settings, PAC or WPAD, and every request DIRECT to the
   broker), formatted with the checkout's pinned clang-format, plus that
   platform's own layer. Windows adds
   its OS geolocation permission bypass, the en-US locale fallback, the managed
   WebRTC UDP refusal, the named-pipe control writer (`{"v":1,"event":"ready"}`),
   the refusal of shell launches (external protocols, opening or showing files
   and folders) and no Crashpad handler for a managed browser. It also ignores
   external extensions, and closes paths that reach the
   network outside chrome.exe or the broker: BITS, SSPI (NTLM and Negotiate),
   file URLs, Media Router and mDNS, other programs, native messaging and Web Share.
   Managed Windows browsers also ignore host registry/GPO policy, refuse native
   WebAuthn/passkey access and host-browser imports, and suppress Windows
   notifications, Jump Lists, PWA installation, shortcuts and background startup.
   Helpers inherit the managed marker before platform initialization; an invalid
   managed profile path exits before falling back to the host Chrome profile.
   All managed Windows `file://` loads are refused before file access, including
   the entry point that bypasses ordinary file security checks. This also refuses
   local HTML/PDF navigation, avoiding host-network access through mapped drives
   or directory reparse points without resolving their targets.
   Explicit HTML/CSV file imports, ordinary password autofill, printing, download
   quarantine, settings, Bluetooth/HID/USB/Serial and file dialogs remain in scope.
3. macOS only: `macos_spawn_patch.py --apply`, the controlled-spawn and Seatbelt
   changes plus the opt-in Cocoa first-frame diagnostics. Windows keeps
   Chromium's own sandbox and helper launching.

The final shared product recipe adds the production private DevTools channel to
the existing managed control pipe. Each client has an independent bounded CDP
session; no debugging listener or diagnostic buildflag is enabled. Attachment
checks apply to all target types, including workers; page attachment also checks
the configured profile and WebUI status. Dedicated workers must pass the same
ancestor-frame check even before their script URL is known. The private connection refuses browser
context creation/disposal, protocol delegation and browser termination, preserving
the account's selected profile and proxy. Native packaging requires the ready
capability marker in the actual control module and emits `devtools_ipc: 1`.
Both packagers (`package_macos.py`, `windows-build/core_package.py`) add
`lan_access: 1` only when that module contains the local-network page marker
`<meta name="cm-lan-access" content="1">` exactly once, and refuse a staged copy
whose capability differs from the built source.

```sh
python3 -B scripts/browser/build/apply_patches.py --platform macos-arm64
python3 -B scripts/browser/product_patch.py --platform macos-arm64 --apply
python3 -B scripts/browser/macos_spawn_patch.py --apply
python3 -B scripts/browser/build/run.py --stage hooks
python3 -B scripts/browser/build/run.py --stage gen --diagnostic
python3 -B scripts/browser/build/run.py --stage compile \
  --target cm_browser_bootstrap_unittests \
  --target cm_account_fingerprint_unittests \
  --target cm_browser_network_unittests --jobs 6
python3 -B scripts/browser/build/run.py --stage test \
  --target cm_browser_bootstrap_unittests \
  --target cm_account_fingerprint_unittests \
  --target cm_browser_network_unittests
python3 -B scripts/browser/build/modified.py --jobs 6
python3 -B scripts/browser/build/export_bundle.py
# After the full Chrome build completes:
python3 -B scripts/browser/build/inspect_bundle.py
```

On the Windows build host (with the toolchain activated by `windows-build/`):

```sh
python3 -B scripts/browser/build/apply_patches.py --platform windows-x64 --work-dir w
python3 -B scripts/browser/product_patch.py --platform windows-x64 --work-dir w --apply
python3 -B scripts/browser/build/run.py --platform windows-x64 --work-dir w --stage hooks
python3 -B scripts/browser/build/run.py --platform windows-x64 --work-dir w --stage gen --production
python3 -B scripts/browser/build/export_bundle.py --platform windows-x64 --work-dir w
```

`product_patch.py --check` and `macos_spawn_patch.py --check` confirm that the
recipes still reproduce what each layer applied. A layer refuses to re-apply a
file that a later layer has since changed; regenerate all layers on a fresh
pinned checkout instead. A checkout patched by the earlier combined
controlled-spawn recipe is refused by both layer tools for the same reason.
`modified.py` and `inspect_bundle.py` remain macOS-only.

The initial application rejects existing state, foreign source pins, unexpected
tracked edits and altered files. The `hooks` stage runs only five local upstream
version/header generators; it does not run the network/download/cleanup hooks.
Every stage defaults to the existing 70 GiB shared task budget, 32 GiB free headroom and
5 GiB margin. The guard terminates only the process group it started. Build
outputs and downloaded source data are never automatically cleaned.

An explicitly approved larger build may pass `--budget-gib 128 --headroom-gib 64`
to prepare, apply, product, macOS spawn, build and macOS package commands, including
patch refresh and the modified-object or spawn syntax checks. Budgets
above 70 GiB require at least 64 GiB headroom and cannot exceed 128 GiB. The fixed
5 GiB margin and the same shared budget root are retained; options are per command.

GN uses the pinned GN, clang, Rust and Python supplied by the source dependencies.
Build children exclude inherited compiler include/library/SDK overrides; no global
environment or Git settings are changed. The gate build enables private CDP pipe
support with `cm_browser_gate_build=true`; the bootstrap's production default is
false. Only `cm_browser_mode.cc` includes the dedicated diagnostic buildflag
header. The legacy flag in Chromium's shared header stays false, so switching
between `--diagnostic` and `--production` does not rebuild unrelated browser
components. Re-enabling diagnostics from an existing production output requires
the explicit `--diagnostic` option. Chromium's native sandbox is retained.
Every build sets `dcheck_always_on = false`, as official Chrome does: a
non-official build otherwise aborts the browser on any failing upstream DCHECK.
`gen` moves an output configured before this setting to it, and both packagers
refuse an output whose `obj/base/base.ninja` still defines `DCHECK_ALWAYS_ON`.

If a compile failure requires a patch correction, edit the responsible recipe or
native module and preserve/apply the delta with:

```sh
python3 -B scripts/browser/build/refresh_patches.py --reason 'Concrete compile correction'
python3 -B scripts/browser/build/run.py --stage gen --diagnostic
```

The refresh verifies every current owned file against its previous receipt and
only adds recipe files when their destinations do not exist. It preserves all original and
incremental patches. To restore the exact source before the bundle, an explicit
`apply_patches.py --revert` checks hashes and reverses only recorded patches;
foreign local changes cause refusal, never a reset or cleanup.

Compilation, native unit-test execution, browser navigation, account isolation,
fingerprint stability and OS network containment are separate evidence stages.
Compile receipts leave `runtime_gate` and `native_tests` as `not_run`;
successfully compiling a target is not runtime acceptance. The explicit test
stage records the real Chromium gtest XML results and requires a positive test count and zero
failures. It still leaves the browser's `runtime_gate` as `not_run`.

The inspection receipt hashes the app launcher, framework binary, every output
component dylib, bundled framework dylib and helper executable. Its sorted
`runtime_manifest` contains `{path, sha256, bytes}` records; `runtime_manifest_sha256`
hashes that list as UTF-8 JSON with sorted keys and compact separators. Runtime
diagnostics must verify those actual files before and after use, because hashing
only the small launcher does not identify changed component code. Inspection
records signature verification separately and never re-signs or moves the bundle.
