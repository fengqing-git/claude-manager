# Native browser diagnostic

This directory tests a real, visible stock Chrome in newly created dedicated
profiles. It never attaches to an existing browser, modifies the installed app,
uses headless mode, disables native sandboxing, or starts a debugger TCP port.
The macOS launcher explicitly maps DevTools pipes to FD 3/4 and marks every other
descriptor close-on-exec using the real `POSIX_SPAWN_CLOEXEC_DEFAULT` mechanism.

```sh
python3 -m unittest discover -s scripts/browser/gate -p 'test_*.py' -v
python3 scripts/browser/gate/native_baseline.py --profiles 3
```

The runtime diagnostic requires macOS, stock Google Chrome, Xcode, an active GUI
session and permission to observe this launch's windows. It uses a temporary
loopback HTTP fixture and persistent **test-only** cookies/localStorage. Three
profiles each open two native tabs, read actual page/iframe/DedicatedWorker/
SharedWorker/ServiceWorker Canvas and supported offline Audio outputs, exit,
restart, and check history plus storage isolation.
The OS sandbox state of the real renderer/GPU PIDs and visible native window
bounds are recorded, with a screenshot of only this launch's own window when
screen-capture permission is available. `sandbox_check` establishes that a sandbox is present; it
does not inventory its complete rules. Only the diagnostic's own process group
may be signalled during cleanup. Any pre-existing Chrome PID disappearance is
retained as an unresolved observation, never dismissed as harmless.

The cross-realm consistency sample uses opaque geometry, so native differences
in native worker text rendering cannot masquerade as seed propagation failures.
A separate text Canvas hash is retained for **every** realm and must remain
stable after a profile restart. Stock Chrome 155 on this Mac produced matching
page/iframe/DedicatedWorker text hashes and different SharedWorker/ServiceWorker
text hashes; the original failing combined-text fixtures are retained in runs
`85679d4f185345559913dec8cf06e490` and `ee1edec80764447c9650306a51d01c2d`.
The geometry-only comparison still requires all five realms, readback/PNG
consistency, and identical source-coordinate crops. This does not establish
custom fingerprint propagation before the patched core has run.

Artifacts are retained under `target/browser-engine/native-baseline/<uuid>/`.
Summary files contain hashes, bounded observations and dedicated test IDs; raw
DevTools payloads are not logged. Stderr is private to the new run directory.
The executable and diagnostic-source hashes are retained. Existing browser-engine
disk limits and the 37 GiB free-space floor apply to this diagnostic as well.

**This is a diagnostic, not the custom-core acceptance gate.** It deliberately
records `custom_core=false`, `product_runtime_gate=not_passed`, and does not prove
HTTPS through the broker, OS-enforced direct-network denial, custom fixed
fingerprint differences, Claude login, Windows, or account lifecycle integration.
Stock Chrome is expected to have common fingerprints across profiles. The
loopback fixture must not be used to relax the production broker's public-IP
destination policy. The custom gate build has a separate compile-time-only
DevTools pipe option; production builds reject that switch.

## Patched-core diagnostic

After a complete `out/CmGate/Chromium.app` build, this separate command exercises
the real native seed configuration, `open`/`close` control messages, IPC transport,
per-account readouts and persistence using three new identities:

```sh
python3 scripts/browser/gate/core_diagnostic.py --acknowledge-diagnostic-only
```

`fixture_broker.py` is a **test-only** broker that accepts only the owned
`127.0.0.1:<fixture-port>` destination. It refuses all external destinations and
external DNS. It is neither the Rust harness nor production `cm-netstack`, and it
does not weaken their public-destination policies. The endpoint uses bounded
frames, connection limits and private inherited descriptors; it never exposes a
proxy listener. Identities are stored only in owner-private diagnostic files;
a corrupt identity refuses restart instead of being replaced.

Both patched-core diagnostics hash all 535 runtime binaries against the owned
schema-1 build inspection before and after execution, including component
libraries rather than only the small launcher. Added, changed, escaped or missing
files and stale/failed build evidence refuse execution. Every observed renderer
and GPU must enter its native sandbox within a bounded interval; merely finding
one sandboxed renderer is insufficient. Natural helper shutdown has a 15-second
deadline and uses executable/start-time ownership, including profile-specific
detached processes. A vanished pre-existing Chrome process remains unresolved.

This diagnostic can prove fixed native readouts when it actually passes. It
still records `product_runtime_gate=not_passed`: HTTPS, real proxy failure,
OS-enforced network containment, Windows and Claude acceptance require separate
evidence. It must never enable product browser admission.

## Controlled external TLS diagnostic

Build the standalone Rust harness `cm-browser-gate-harness` into
`target/browser-gate-harness/debug/` (a prototype kept in the private repository), then
explicitly opt in to public test traffic:

```sh
python3 scripts/browser/gate/tls_diagnostic.py --acknowledge-external-diagnostic-only
```

The real patched Chromium keeps native TLS and certificate checks. Its private
network endpoint is handed to the actual Rust harness, which uses the existing
`cm-netstack::Socks5` transport and unmodified public-destination policy. The
loopback SOCKS fixture requires fresh random credentials and only allows TCP 443
to public IPv4 answers for `example.com` and `expired.badssl.com`. Its sole DNS
endpoint, `8.8.8.8:53`, is an **explicit controlled DNS-over-HTTPS bridge** to
Google Public DNS; queries, responses, names, types and sizes are bounded. This
avoids this host's fake-IP DNS answers without allowing them through product
policy. It is a test fixture, not an account proxy configuration or DNS fallback.
The wire bridge follows the official [Google DoH POST API](https://developers.google.com/speed/public-dns/docs/doh).

The diagnostic requires a valid HTTPS document and native verified certificate
details, rejection of an expired certificate, navigation failure while this
fixture is paused, recovery, and failure after this owned Rust endpoint is
terminated. It never ignores certificate errors or changes OS network policy.
It records actual native renderer/GPU sandbox presence and owns all temporary
processes. Artifacts remain under `target/browser-engine/tls-diagnostic/`.

Even a passing result is **not** OS-enforced containment, a remote account proxy,
production NetStack lifecycle integration, packet proof, Windows proof or Claude
login. It always records `product_runtime_gate=not_passed`. Failure and cleanup
observations are retained; no product browser can be admitted using this result.
