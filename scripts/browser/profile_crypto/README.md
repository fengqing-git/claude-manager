# Account profile encryption

The macOS product layer requires `encryption` in the first private control frame:

```json
{"encryption":{"version":0}}
{"encryption":{"version":1,"key":"64 lowercase hexadecimal digits"}}
```

All existing configure fields remain required, including the three nullable
geolocation fields. No key or maintenance mode is accepted from an argument,
environment variable, URL, or later control message. Version 1 installs only the
`cm1` AES-256-GCM provider. It does not register the shared Keychain provider.
Version 0 refuses an account-key marker or recognized account ciphertext.

After the process singleton is held, before `CreateFeatureList` reads `Local State`,
normal and maintenance launches send:

```json
{"v":1,"event":"encryption_ready","profile_crypto":1,"profile_rekey":1,"encryption_version":1,"format":1}
```

Version 0 returns `encryption_version:0`. Any failure returns a fixed
`profile_error` code and a nonzero process exit. A normal launch continues to the
existing browser `ready` handshake only after the marker has been verified.
The signed package advertises `profile_crypto:1` and `profile_rekey:1` only when
its built module contains the new handshake. Rust must require both capabilities.

Offline rekey adds the following object to the first configure frame:

```json
{"operation":{"kind":"rekey_profile","targetAccount":"32 lowercase hexadecimal digits","targetKey":"64 lowercase hexadecimal digits","nonce":"32 lowercase hexadecimal digits"}}
```

`user-data-dir` must point to the already private, stopped profile **copy**.
The daemon owns its lifecycle lock and validates that the source is unchanged.
The native routine never accepts another path in the frame, creates a browser
profile, opens a tab, or starts a network broker. Existing control/network
socketpair descriptors are used; the network descriptor is an unused placeholder.
The target key must differ from the source key when the source uses version 1.
Legacy maintenance uses an existing-only Keychain provider: a missing or denied
shared Safe Storage entry fails the copy without creating or replacing an entry.
The normal browser provider retains its existing creation policy.
Preflight uses dedicated, bounded worker threads for legacy Keychain reads and
LevelDB background work. It neither starts nor waits on the global ThreadPool,
which Chromium starts only after this early startup hook.

The last successful frame is strictly:

```json
{"v":1,"event":"rekey_complete","profile_crypto":1,"format":1,"account":"32 lowercase hexadecimal digits","nonce":"32 lowercase hexadecimal digits","stores":3,"values":12}
```

The daemon must also observe EOF and exit 0. Partial failure makes the copy
unusable; no successful marker is published, and the caller retains the failed
copy as private diagnostic evidence. The source is never passed to this routine.
Stats contain fixed store categories and counts, without origins, credentials,
key material, or row contents. When the copy left sign-ins out, the frame adds
`"left_out":{"kinds":[…],"sites":[…]}`: kinds from `device_session`, `passkeys`,
`chrome_sign_in` and `app_bound_cookie`, and at most 64 sorted host names (scheme
and leading dots removed, lowercase, `[a-z0-9.-]` only) so the person knows where to
sign in again. The daemon shows them to the person and never logs them.

`CM Profile Key` contains a format-1 marker encrypted with the copy key. Its
`chromium_major` 156 is part of that format and stays 156 in newer cores; the newest
profile a core opens is `kNewestProfileMajor` in `cm_profile_crypto_entry.cc`. Its proof includes the operation nonce and source preference device ID.
The encrypted account label must match the source configuration before any
profile loading or rekey. Import may assign a new target account UUID; only a
successful rekey writes that new account into the marker. A missing marker is allowed only for an empty
new profile (empty directories and the owned diagnostic log are harmless).
The three exact root `SingletonLock`, `SingletonCookie`, and `SingletonSocket`
runtime artifacts are ignored without following their links; Chrome establishes
them before this preflight. Other symbolic links remain forbidden during rekey. Normal legacy startup only
inspects fixed browser-owned stores, ignores opaque website trees, and uses
read-only Table/WAL inspection or a private SQLite WAL copy without opening
source databases for recovery.
Cross-machine startup verifies old preference authenticators, then recomputes
them for the destination device before normal profile loading. It does not change
the global preference validator or shared Keychain entries.

Conversion is limited to Chromium-owned paths: root `Local State`, direct
`Default`/`Profile N` and Chromium's reserved `System Profile`/`Guest Profile`
stores, their `Network`, `Sessions`/`Sessions_Encrypted`,
`Sync Data`, and the native persistent `Storage/ext/<domain>/<partition>` roots.
Website and extension files with matching basenames are never interpreted as
browser stores. Supported native stores are Cookies (including Extension Cookies and partition
databases), Login Data/password notes, Web Data tokens/cards/IBANs/CVCs/autofill
entities/search hashes, encrypted Bookmarks, Sessions version 5, Sync Nigori,
Sync entity suppression, GCM device credentials, History Embeddings, page content,
and encrypted preference values/authenticators. Ordinary IndexedDB, extension
files, CacheStorage, and service-worker state are copied without interpretation.
New or damaged recognized ciphertext, unsupported schemas and unsafe filesystem
entries fail the copy. Sign-ins bound to this device cannot be made portable by
rewrapping an AES key, so the copy leaves them out: a non-empty Device Bound Sessions
store (with its SQLite side files), the passkey enclave state, `token_service` rows
with a `binding_key`, rows of a `device_bound_sessions` table and, on Windows,
app-bound (`v20`) cookies. The sites they belong to need a new sign-in after import.

All managed profiles, both legacy and account-key, restore persisted session cookies independently of
startup-tab preferences. Managed shutdown keeps session state and flushes all
loaded cookie stores. Session data already deleted by an older core cannot be
recovered. Server-side login revocation, hardware credentials, and physical
device differences remain outside the portability guarantee.

## Windows

`windows_patch.py` renders the same protocol and stores for Windows; the Mac recipe
and output are unchanged. The Windows differences are:

- Keychain code is absent. A version 0 copy reads the standard
  `os_crypt.encrypted_key` from the copied `Local State` through DPAPI, with UI
  forbidden and only the existing key: no key is created and no elevation service
  is contacted.
- A version 1 browser skips `os_crypt_async::Init`, so a cm1 profile never gains a
  machine-bound key. Rewriting `Local State` removes the whole `os_crypt` dictionary
  from the copy, including any wrapped or app-bound key.
- `v20` cookies are left out (`app_bound_cookie`); `v20` values in known database
  columns, LevelDB and preferences still fail with `device_bound_data`; other files
  fail their decrypt with a fixed code. Unknown columns
  are recognized by Windows' AES-GCM shape.
- Profile files must be plain, single-link files with no reparse point in any parent.
  The owner must be the user, SYSTEM or Administrators, and only those may hold write
  access, plus Chromium's own `lpacChromeNetworkSandbox` capability, which real
  profiles carry on `Default\Network`. The singleton `lockfile` at the profile root is the one skipped entry,
  because Windows holds it delete-on-close during preflight.
- Read-only inspection uses an `immutable=1` URI when no WAL has content. A WAL
  copy goes beside the database, since `%TEMP%` may not be private.

The account key reaches the core only in the private first frame. The daemon keeps it
in Credential Manager, where Windows protects it with DPAPI.

The synthetic native test target is `//chrome/common:cm_profile_crypto_unittests`.
It does not access real Keychain entries. On Windows it uses real DPAPI for the current
test user with synthetic keys. Passing it is not a substitute for
launching the newly packaged core with a synthetic profile, reading a cookie
through the real browser, closing it, and reading it again after rekey/import.
