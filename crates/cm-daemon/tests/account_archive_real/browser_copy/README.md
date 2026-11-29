# Private browser + Linux archive acceptance

This fixture is opt-in and has not run merely because it compiles. It uses a new
source account and a new destination data root. It never attaches to an existing
daemon, changes the general clipboard, or calls a model provider.

Run a newly signed `account_archive_real` test program inside an owned fixture
App. The App must contain the actual intended browser, VM helper, browser
launcher, MCP resources and offline Linux packages, signed with the same named
identity. Set `CM_ACCOUNT_ARCHIVE_BROWSER_CONFIG` to a new private JSON file and
invoke only:

```text
<private-test-app>/Contents/MacOS/account_archive_real --exact browser_copy::encrypted_browser_copy_preserves_login_storage_fingerprint_and_linux --ignored --nocapture
```

The JSON fields are camelCase. Each asset is an object with `path`, `bytes` and
lowercase `sha256` fields. All paths are absolute and canonical:

```json
{
  "root": "/private/tmp/ab-<new-short-nonce>",
  "projectRoot": "/Users/<user>/Developer/cm-copy-fixture-<new-short-nonce>",
  "nonce": "<32 lowercase hex characters>",
  "sourceEncryptionVersion": 1,
  "testProgram": {"path": "<App>/Contents/MacOS/account_archive_real", "bytes": 0, "sha256": "<actual signed SHA256>"},
  "helper": {"path": "<App>/Contents/MacOS/cm-vmhelper", "bytes": 0, "sha256": "<actual signed SHA256>"},
  "coreManifest": {"path": "<App>/Contents/Resources/browser/Chromium.app/Contents/Resources/cm-browser-manifest.json", "bytes": 0, "sha256": "<actual SHA256>"},
  "mcpManifest": {"path": "<App>/Contents/Resources/mcp/chrome-devtools/manifest.json", "bytes": 0, "sha256": "<actual SHA256>"},
  "baseComponents": "<reviewed immutable Debian Linux image cache>",
  "offlinePackages": "<App>/Contents/Resources/linux-packages"
}
```

Both roots must not exist and must have canonical parents owned by the current
user. Neither root may contain the other. The fixture creates both with mode
0700. `root` holds private daemon, VM and browser data; keep its path short
enough for the private daemon socket. `projectRoot` holds only the two fresh
shared projects and must be outside private application data, in a location
allowed by the unchanged product folder-sharing rules.
The base must be the pinned ARM64 Debian image `20261001-2618`, 3,221,225,472 bytes;
the fixture verifies its full official SHA-512 before creating private COW disks.
The core must report `gate_build=false`, `profile_crypto=1`, `profile_rekey=1`,
`devtools_ipc=1` and `local_services_gate=1`.

Run mode 1 first, then mode 0 using a separate root and nonce. Mode 1 creates a
portable source key in its private MemoryStore. Mode 0 tests the legacy source
key through the signed core's existing Keychain provider. A system permission
prompt is not automatically approved. Neither mode exposes a Keychain secret.

The receipt requires real guest MCP initialization, 35 tools, actual page and
script calls, preserved HttpOnly session/persistent cookies, localStorage and
IndexedDB, matching fingerprint results, unchanged source profile/disk across
export, preserved session data before target browser startup, and a fresh
destination key reference/material. Both `Sessions` and `Sessions_Encrypted`
are included. Version 3 files and both DOM-storage layouts retain their raw hashes;
version 5 files are decrypted with the fixture's account key and compared by
ordered command digest, record count, and the known source page URL/nonce.
Encrypted file hashes are recorded but are expected to change during rekey.
DOM-storage evidence covers legacy `Session Storage` / `Local Storage` trees
and pinned Chromium 156's `SessionStorage` / `LocalStorage` SQLite files,
including any `-wal`, `-shm` and `-journal` sidecars. The source, archive and
unopened target must contain the same complete file set, sizes and SHA-256
hashes. On the SQLite layout, a private copy is queried read-only to match the
exact owned origin, `cm-account-copy` key and uncompressed UTF-16 nonce; missing
storage or a missing nonce fails. The source page also reads back its written
`sessionStorage` value. A newly created target tab does not establish that an
old tab's session namespace was restored; restoring that tab in the UI remains
unverified by this fixture.
The source-integrity hash also covers the root `RunningChromeVersion` symlink's
type and target bytes after requiring an owned, valid Chromium-version marker.
It never follows that link. The archive omits this runtime marker; nested copies
or arbitrary symlinks remain rejected.

For legacy mode 0, the test does not read the global Keychain key. It decrypts
only this test's age archive manifest, verifies all sparse-entry hashes while
streaming, and uses its copy key to inspect the archived version 5 commands.
Those commands must match the imported profile, retain every original file and
record, and include the page previously observed through source MCP. The native
copy operation separately verifies each source-to-copy plaintext roundtrip.
This is logical session preservation evidence, not a claim that a restored tab
was selected by the browser UI. The local fixture server allows cookie
creation only once, so target or source-reuse checks cannot recreate missing
cookies. Source reuse is a separate legitimate boot, after the export-integrity
comparison.

Mode 1 also puts one test-only encrypted canary in the source's `Local State`
after its browser has closed. Its path is
`sync.encryption_bootstrap_token_per_account.cm_archive_fixture_<nonce>`: this
profile-only preference is inert in `Local State`, while the existing converter
recognizes its encryption format. The test verifies its plaintext after export,
inside the age archive, after the imported browser starts and closes, and after
source reuse. This catches early `Local State` caching that could overwrite
fresh ciphertext on a later flush. Mode 0 does not inject this canary or read
the global key. No production preference allowlist is changed.

The source and destination use different MemoryStores and different account
UUIDs while retaining the original fingerprint seed. The stopped source and
imported `vm/uefi-vars.fd` must have identical sizes and SHA-256 hashes. Each
real guest SSH probe checks its NIC's MAC against the original source UUID and
requires the guest address `10.98.0.2`; deriving the imported NIC from its new
CM UUID fails this check.
The fixture requires the import result to have a fresh UUID and uses that ID for
all destination browser, VM, storage and cleanup operations. Local-service and MCP
grants are confirmed absent after import and explicitly enabled only for these
new accounts. After checking the imported Linux contents, the fixture keeps that
VM running while booting the source. Parallel SSH probes and two live
`InstanceGet` responses must show both running, with different kernel boot IDs
and the same preserved NIC MAC. Source browser reuse occurs while the target
stays running; a final target SSH probe must keep its boot ID unchanged. This
tests same-host coexistence with the copied UEFI variables and NIC identity. These are runtime requirements, not results of
compiling this fixture. Cleanup requests ordinary browser and VM shutdown, then waits for
the private daemon. Exceptions and timeouts also enter cleanup. No `--force`,
external website, existing account, Keychain CLI command or real inference is
part of the test. All private artifacts are retained, including failures.

This is same-Mac isolation/format acceptance. It cannot establish physical
cross-Mac compatibility or continuation of a third-party login session.
