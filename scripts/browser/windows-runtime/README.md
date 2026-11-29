# Windows native runtime gate tools

These are dedicated prototypes, never product browser admission. All runtime
artifacts are retained under `.build/<uuid>/` locally and a new
`D:\cm-browser-runtime-gate\<uuid>` remotely. No existing app or account profile
is opened.

```sh
python3 -B -m unittest discover -s scripts/browser/windows-runtime -p 'test_*.py' -v
python3 -B scripts/browser/windows-runtime/deploy.py
python3 -B scripts/browser/windows-runtime/build.py <new-run-id>
python3 -B scripts/browser/windows-runtime/run_gui.py <new-run-id>
```

The original GUI/handle fixture has completed real Windows native execution.
Its report deliberately says `browser_runtime_gate=not_run`. It proves the
limited interactive-token route and private HANDLE prerequisites, not Chromium,
fingerprints, TLS, WFP containment, or Claude login.

Phase 2 uses new source snapshots and roots. Register each root with the source
agent's shared fresh-stat budget before approved Python staging:

```sh
python3 -B scripts/browser/windows-runtime/stage.py <registered-new-run-id>
python3 -B scripts/browser/windows-runtime/run_runtime.py <registered-new-run-id> --prerequisites
```

This physically copies the already verified official Python with different file
IDs and matching hashes, only changes the new copy's private `._pth`, and reserves
space for profiles/logs. Original SDK/source/Python permissions remain unchanged.
Do not stage an entire build output, use hardlinks, expose a TCP debugger, disable
the Chromium sandbox, ignore certificate errors, or substitute JS fingerprints.

The native AMD64 portable-runtime prerequisites also completed real console
execution on 2026-10-25. See the separate evidence JSON: protected identities,
sync/async NPFS and foreign-job rejection are not browser acceptance.

`win_browser.py`, `round_trip.py`, `browser_diagnostic.py` and `tls_probe.py`
prepare a private-pipe Core diagnostic. `core_manifest.py` refuses stale pins,
unrun native tests, altered DLL/resources, extra files, reparse points and
hardlinks. The Core entry point remains unavailable until a real source build
receipt and every GN runtime dependency have been verified and physically
staged. No stock or installed-browser fallback exists.

`stage_core.py` validates the source agent's selected receipt SHA, linked
compile/test receipts, actual gtest XML, reviewed patches and exact GN dependency
list. Run the read-only plan before copying so the actual bytes and shared budget
can be reviewed; use a fresh complete snapshot that includes `core_stage.py`.

```sh
python3 -B scripts/browser/windows-runtime/stage_core.py <fresh-run-id> --source-receipt-sha256 <real-receipt-sha>
python3 -B scripts/browser/windows-runtime/stage_core.py <fresh-run-id> --source-receipt-sha256 <real-receipt-sha> --copy-exact-runtime-deps
```

The clone uses physical files, different IDs, matching hashes, source ACL digests
before/after, and native AMD64 PE/numeric version inspection. These source-copy
APIs await real Windows Core staging; offline receipt fixtures do not prove a
browser was built. Missing, failed or changed source evidence refuses staging.

```sh
python3 -B scripts/browser/windows-runtime/run_protected_runtime.py <core-staged-new-run-id> \
  --controller-directory <new-owned-wfp-directory> \
  --controller-sha256 <verified-controller-sha> \
  --source-receipt-sha256 <real-core-receipt-sha>
```

This wrapper installs only the selected Core's persistent WFP denial before
starting the limited console task. Each Core launch rechecks the immutable
stage and every exact WFP rule. Only that console SID may read the new objects;
the BFE engine ACL and existing objects are unchanged. Cleanup refuses to
remove denial while a matching Core process remains. The wrapper attempts
cleanup after preparation failures and records cleanup failures separately.
Calling `run_runtime.py` directly cannot bypass the same native-launch check.

Public HTTPS diagnostics use a physically staged Rust broker built from
`cm-netstack`, a local controlled proxy and the certificate-negative endpoint.
Browser TLS verification remains native. These diagnostics and their
pause/restore and IPC-cut observations do not establish packet containment,
Claude login or product readiness. Both prerequisites and Core tasks retain
`product_runtime_gate=not_passed`.

Uploads use bounded batches below 12 KiB. A larger one-shot transport attempt
timed out before a remote root was observed; its `not_verified` record remains.
