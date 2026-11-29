# Private real-guest local-service acceptance

This fixture is test source, not completed browser acceptance. It never connects to the installed
daemon or existing accounts. The ignored test starts two new Linux VMs, a private in-process
real daemon, signed production browser cores, and the genuine guest `cm-mcp` bridge.

Root prepares a new signed `.app` whose `Contents/MacOS/` contains this integration test binary,
the reviewed `cm-vmhelper`, and `cm-browser-launcher`. Its `Contents/Resources/` must contain the
matching signed production `browser/`, `mcp/chrome-devtools/`, and pinned `linux-packages/`.
The App itself, helper, Node, launcher, and browser must satisfy the existing signer checks.
No Bundle validator is bypassed. `Options` supplies private Paths, MemoryStore, and home directly;
there is no trust-changing environment override inside the App.

The genuine guest MCP `list_pages` uses the existing built-in lazy browser-open path, which
opens `about:blank` internally. The fixture never submits `about:blank` to public BrowserOpen
(that API requires HTTP(S)), and never uses its default Claude website URL.
`actions.jsonl` and stdout record only fixed action names and error codes, excluding RPC
parameters, URLs, error messages, keys, and terminal contents.
Navigation also requires the pinned tool's exact successful-navigation line: the official MCP
tool can report a navigation timeout without setting `isError`. A failed exercise records only
its own servers' bounded connection/hit/error counters before normal cleanup.

Compile and clippy without starting any resource:

```sh
cargo test -p cm-daemon --all-features --test real_browser_local_services --no-run
cargo clippy -p cm-daemon --all-features --test real_browser_local_services -- -D warnings
python3 crates/cm-daemon/tests/real_browser_local_services/test_source.py
```

The parent agent builds/signs, binds all hashes, and executes the newly signed test program:

```sh
CM_LOCAL_BROWSER_CONFIG=/absolute/private/seed.json \
  /absolute/private/LocalServiceFixture.app/Contents/MacOS/real-browser-local-services \
  --exact guest_host_loopback_sw_revocation_generation_and_hmr_are_isolated \
  --ignored --nocapture --test-threads=1
```

The seed denies unknown fields. Every asset has its actual absolute `path`, `bytes`, `sha256`:

```json
{
  "root": "/absolute/private/cm-local-0123456789abcdef0123456789abcdef.noindex",
  "nonce": "0123456789abcdef0123456789abcdef",
  "baseComponents": "/absolute/reviewed/public-components",
  "testProgram": {"path": "/absolute/private/LocalServiceFixture.app/Contents/MacOS/real-browser-local-services", "bytes": 1, "sha256": "REPLACE_WITH_REVIEWED_SHA256"},
  "helper": {"path": "/absolute/private/LocalServiceFixture.app/Contents/MacOS/cm-vmhelper", "bytes": 1, "sha256": "REPLACE_WITH_REVIEWED_SHA256"},
  "coreManifest": {"path": "/absolute/private/LocalServiceFixture.app/Contents/Resources/browser/Chromium.app/Contents/Resources/cm-browser-manifest.json", "bytes": 1, "sha256": "REPLACE_WITH_REVIEWED_SHA256"},
  "mcpManifest": {"path": "/absolute/private/LocalServiceFixture.app/Contents/Resources/mcp/chrome-devtools/manifest.json", "bytes": 1, "sha256": "REPLACE_WITH_REVIEWED_SHA256"},
  "offlinePackages": "/absolute/private/LocalServiceFixture.app/Contents/Resources/linux-packages",
  "hmrArchive": {"path": "/absolute/reviewed/linux-vite-hmr.tar.gz", "bytes": 1, "sha256": "REPLACE_WITH_REVIEWED_SHA256"}
}
```

The output root must not exist, its parent must be owned and mode0700, the Unix socket path
must fit, and at least104GiB must be available (two16GiB disks plus retained64GiB headroom).
The base must be the fixed public Debian ARM64 image20261001-2618 with its compiled SHA512.
No existing guest disk, auth file, user home, credential, or API provider is read.

`hmrArchive` is a gzip tar of regular files and directories only, no symlinks or hardlinks:

```text
node
node_modules/vite/...
node_modules/@rolldown/binding-linux-arm64-gnu/...
node_modules/<the other pinned runtime packages>/...
LICENSE.node
manifest.json
```

The manifest contains `version:1`, `platform:"linux-arm64-gnu"`, `nodeVersion:"22.23.4"`,
`workspaceLockSha256`, the exact ordered `packages` array from `dependency-pins.json`, and
`files:[{path,size,sha256}]` for every regular file except the manifest itself. Additional
provenance fields may record official Node archive SHA256 and npm SRI receipts. Root verifies
those download receipts before binding the whole archive SHA256. Limits are256MiB compressed,
768MiB expanded,8192 members, and1MiB manifest. Native dependencies must be Linux ARM64 GNU,
never Mac `.node` files. The fixture runs no npm/pnpm commands or install scripts.

The guest controller verifies every archive member and package, then launches only the trusted
`hmr_server.mjs` embedded in the reviewed integration binary. It creates a nonce-named project
inside that guest's private temp directory. Vite binds127.0.0.1 with strict port/no config/no env,
and uses real WS HMR. Updating A's own module must change A's DOM while keeping its random page
sentinel; B's module and host nonce remain unchanged. A full-page reload is a failure.

Acceptance assertions include:

* Host, guest A, guest B bind fixed127.0.0.1 at the same port and return distinct nonces.
  Each account's `localhost` and `127.0.0.1` reach its own guest; `host.cm.localhost` reaches host
  only after that account's explicit Host grant. Unpermitted requests do not increase host hits.
* Each real guest invokes `/usr/local/libexec/cm/cm-mcp connect builtin:chrome-devtools`.
  Its genuine initialize,32 tools, fresh blank page, and page-scoped evaluate are saved.
* Real guest HTTP cache must hit without another server request. Queued SW synthetic/stream
  replies and six unread HTTP-cache/CacheStorage clone/tee readers stay denied after
  revoke-ACK, reenable-ACK, and release. B's existing HTTP/WS remain usable.
* Closing the owned browser, taking the own server offline, and reopening the own profile must
  recover cached SW offline navigation with a different SW-global boot nonce. Unregistering
  only the own scope and navigating again must yield an uncontrolled page with working HTTP.
* Public `InstanceStop` first closes the old account browser, so generation acceptance proves
  old core/bridge/session EOF, a new guest boot ID, and successful current guest route; B's
  original WS remains open. It does **not** claim a live old core was retained across restart.
  The lower-layer generation regression separately rejects an old SSH generation handle.

Every controller/MCP request has a bound; the whole exercise is bounded at1500s, followed by
bounded normal cleanup. Panics/errors also enter cleanup. Only nonce-verified pages are closed,
only own SW/cache/server resources are removed, and public normal BrowserClose/InstanceStop
operate only on the two newly created UUIDs. No force stop, broad kill, reboot, service change,
clipboard, screen/input, camera/mic, login, relay, or model inference is used. Private disks and
failure evidence are retained. A cleanup failure stays a failure in `cleanup.json`/`receipt.json`.

This is Mac acceptance. It does not establish Windows/WFP/ETW or installed-product pass.
