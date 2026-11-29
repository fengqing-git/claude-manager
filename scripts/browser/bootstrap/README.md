# Native account Chrome bootstrap patch

This patch connects the Chrome application layer to the separately reviewed
Blink fingerprint and network broker patches. Native compile and unit-test
results are recorded separately under the owned `native-build` receipts.
Patch application checks and Python unit tests are **not** browser,
worker, network, sandbox, Windows or Claude-login acceptance.

Generate without modifying the source checkout:

```sh
python3 scripts/browser/bootstrap/generate_patch.py \
  --source "$PWD/target/browser-engine/macos-arm64/src" \
  --platform macos-arm64 --output /an/existing/directory/bootstrap.patch
git -C target/browser-engine/macos-arm64/src apply --check /an/existing/directory/bootstrap.patch
python3 -m unittest discover -s scripts/browser/bootstrap -p 'test_*.py' -v
```

The source lock, official origin, every original patch target, unique anchors and
new-file destinations must match. Output and receipt paths must be new. The
receipt always records `build_status: not_run` and `runtime_gate: not_run`.

The control-session, close, regional and geolocation edits that follow this group
are applied by `scripts/browser/product_patch.py` (`control_session.py`) on every
platform, as is `managed_proxy.py`: the browser process never reads host proxy
settings, PAC or WPAD, and the managed network service resolves every request
DIRECT to the broker, so no proxy from prefs, policy, extensions, the command line
or a custom proxy client can add a hop. Windows also gets `windows_geolocation.py` (the OS location permission
never gates a managed account) and `windows_regional.py` (an unavailable account
language falls back to en-US, as on macOS, instead of the host UI language),
`windows_control.py` (control frames on the overlapped named pipe; the ready
event is `{"v":1,"event":"ready"}` because Windows has no spawn broker),
`windows_shell.py` (no external protocol, file or folder hand-off to other
programs), `windows_crash.py` (a managed browser starts no Crashpad handler),
`windows_host_state.py` (no external extensions or installed app queries), `windows_direct_network.py` (no BITS, SSPI, UNC file URLs, Media
Router or browser-process mDNS), `windows_launch.py` (only the browser's own
executable starts; no native messaging, Web Share or default-browser setup) and
`windows_elevation.py` (an elevated browser keeps running instead of relaunching
itself de-elevated through the shell, which would drop the inherited pipes).

Launch the custom browser with exactly these browser-process switches, and no
positional URL. Identity, seed, initial URL and subsequent URLs never use argv:

```text
--user-data-dir=<account-owned-profile-path>
--cm-browser-control-handle=<inherited-native-fd-or-handle>
--cm-browser-network-handle=<different-inherited-native-fd-or-handle>
```

Only builds explicitly generated with `cm_browser_gate_build=true` also accept
the valueless `--remote-debugging-pipe` switch for private acceptance-test IPC.
The default is false, so production builds reject the debugger switch. Gate
launchers must reserve Chrome's native file descriptors 3/4 for CDP and use
different connected descriptors, such as 5/6, for control and network IPC.
On macOS this gate build also appends `use-mock-keychain` internally, so a fresh
acceptance profile does not access the user's real Keychain. This switch remains
unavailable through argv, and production builds keep their normal Keychain
behavior. Persistence under the mock provider is not real Claude-login or
production Keychain acceptance.

Handle values are canonical unsigned decimal integers. Both handles must already
be connected local IPC objects. On macOS, only connected
`AF_UNIX` stream sockets are accepted; duplicate objects are refused and adopted
descriptors receive `FD_CLOEXEC`. On Windows, validation requires a local NPFS
byte-mode client endpoint, no synchronous mode flags, a connected server and no
inheritable handle flag. The Windows NT file/volume information queries and
OVERLAPPED cancellation path are implemented but require actual Windows build
and runtime verification. Validation failures refuse startup; there is no INET
or direct-network fallback. Child processes never read the parent bootstrap
handles. `--no-sandbox`, `--disable-web-security` and `--single-process` refuse
startup, including in child processes.

The trusted launcher writes a four-byte big-endian length in `1..=65536`, followed
by UTF-8 JSON. The initial message is limited to precisely eight scalar fields:

```json
{"v":1,"op":"configure","account":"0123456789abcdef0123456789abcdef","name":"Dedicated gate account","color":"#AABBCC","algorithm":1,"seed":"1111111111111111111111111111111111111111111111111111111111111111","url":"https://claude.ai/"}
```

The displayed values above are public test fixtures. A real seed is generated
and retained by the trusted account manager. The seed must be 64 lowercase hex
characters and account 32 lowercase hex characters. Names contain 1–120 Unicode
characters with no ASCII controls; colors are six hex digits after `#`. URLs are
bounded HTTP(S), with no embedded credentials or literal controls. Unknown,
duplicate, nested, incorrectly typed or unsupported-version fields are refused.
The initial read has a ten-second deadline.

The configure message may also carry one optional `ui_language` string: exactly
`en`, `zh-TW`, `zh-CN` or `ja` (Claude Manager's interface language). Any other
value or type refuses the whole configuration; when absent it is empty. It only
chooses the language of the browser's local-network page
(`scripts/browser/local_services/cm_lan_access_page.cc`), which otherwise follows
the browser's UI locale. The daemon sends it only to a core whose manifest
declares `"lan_access": 1`.

Early startup validates only the bounded schema and pure HTTP(S) URL syntax.
It does not canonicalize a `GURL` before Content registers its schemes. Full
URL validation completes at `PostEarlyInitialization`, before BrowserMain,
NetworkService and renderer creation; until then `IsManaged()` is false and the
seed/network endpoint cannot be consumed. Invalid final URLs refuse startup.

The same control endpoint subsequently accepts only:

```json
{"v":1,"op":"open","url":"https://claude.ai/"}
{"v":1,"op":"close"}
```

Only one control frame can be queued for the UI at a time. Native navigation opens
a foreground tab for the originally loaded profile, preserving Chromium's normal
history and storage. The account name is assigned to the profile/window and the
color uses Chromium's theme service. Parent EOF, malformed control or `close`
requests a clean browser exit on the UI thread, ignoring unload prompts.

The Chrome content browser client consumes the network endpoint once, moves it
directly into the pinned Mojom `NetworkServiceParams` native `PlatformHandle`
field, marks the service managed and removes the system-DNS
remote. A network-service restart without a fresh endpoint fails closed.

The per-process fingerprint seed travels only over Mojo, never argv. A renderer
calls `RequireConfiguration()` and then, still inside `RenderThreadStarted()` and
before its run loop starts, reads the account seed and algorithm with the sync
`[Sync, NoInterrupt] chrome.mojom.CmRendererStartup.GetAccountFingerprint` call,
which the browser answers on its IO thread (`fingerprint/startup_configuration.py`).
So every renderer, including worker-only ones, is configured before any document,
worker or worklet exists. The associated `RendererConfiguration.SetInitialConfiguration`
message still carries the same value; applying it again is a no-op and a
different value aborts (unreachable: both come from one immutable browser value).
If the startup read ever fails, readers get a fixed neutral profile (zero seed,
algorithm 1) until that message arrives; no reader aborts and none falls back to
host values. Cross-account outputs remain runtime tests. The
native parser/IPC tests are provided as `//chrome/common:cm_browser_bootstrap_unittests`.
Their compilation and execution are separate from full-browser acceptance.
