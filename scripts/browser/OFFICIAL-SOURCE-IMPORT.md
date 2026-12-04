# Locked WebRTC source-distribution import

This narrowly scoped fallback is for the recorded WebRTC Git TLS failure. It
does not change Chromium versions, replace other dependencies, verify the
WebRTC Git commit, or pass a build/runtime gate. The primary `source-lock.json`
and its existing ownership markers remain unchanged.

`archive-lock.json` pins the Google-hosted, versioned and generation-qualified
Chromium source tar, its byte size, SHA-256 and MD5, the selected WebRTC file-tree
manifest, and the main Git checkout's exact DEPS/VERSION hashes. The local archive
must retain its original download receipt. The isolated extracted stage must
retain `receipt.json`, including each ordinary member's size, executable bit and
SHA-256. The supplied archive and stage are checked as data; nothing in them is
executed by the importer.

For a new Chromium pin, download the archive to
`target/browser-engine/source-archives/<name>.part` and derive the lock from it.
The tool compares Google's published size and MD5, the pinned DEPS/VERSION bytes
and, when Git delivered WebRTC, every archived WebRTC file with that checkout:

```sh
python3 -B scripts/browser/lock_archive.py --write
```

Verify the existing stage without writing files:

```sh
python3 scripts/browser/import_official_webrtc.py \
  --stage "$PWD/target/browser-engine/macos-arm64/official-webrtc-import-z3f4pjoz"
```

Perform the approved same-filesystem import, then resume the original sync:

```sh
python3 scripts/browser/import_official_webrtc.py \
  --stage "$PWD/target/browser-engine/macos-arm64/official-webrtc-import-z3f4pjoz" \
  --import
python3 scripts/browser/prepare.py --platform macos-arm64 --stage source
```

The importer accepts only a managed workspace with the locked main Git revision.
The existing WebRTC directory must contain only its failed `.git` directory.
It is renamed intact into `preserved-source-checkouts/webrtc-<unique-id>` with
its original directory identity recorded; the original `.gclient` bytes are
also retained there. The verified stage's `webrtc` directory is moved into place,
not copied over an existing directory. Nothing is deleted. Links, hardlinks,
traversal, extra/missing/changed files, unexpected executable bits and mismatched
archives or controls refuse the import.

Only after verification does `.gclient` receive exactly one substitution:
`'src/third_party/webrtc': None`. No generic skip-dependency option exists.
Subsequent preparation verifies the official object, selected manifest, actual
tree and main source pin before accepting this configuration. Every other DEPS
entry keeps its existing sync behavior and `--nohooks --no-history` remain set.
Source-provenance receipts explicitly record `git_revision_verified: false`,
`build_status: not_run` and `runtime_gate: not_run`.

Keep the official archive, its download receipt, stage receipt and preserved
failed checkout while this substitution is active. A crash during either move
leaves a non-complete receipt and all material in place for inspection; preparation
refuses it rather than inventing a verified state. A completed import can be run
again to verify the existing state and repair only a still-original `.gclient`.
The importer never downloads, extracts a full source tar, starts a sync or changes
the source lock. There is no approved Windows archive substitution in this lock.
