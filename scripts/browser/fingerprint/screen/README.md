# Native screen and rendering

The browser uses Chromium's normal host display, resolution, DPR, viewport,
window geometry, zoom, fullscreen and input-coordinate behavior. It no longer
selects or applies a per-account virtual desktop. Common screen readings across
accounts are expected, and moving between host displays follows Chromium.

`patch.py` retains the eleven previously patched source paths in `PATHS` so the
product layer can restore them from its recorded, verified baseline.
Ten paths are returned unchanged after anchor checks; only `screen.cc` retains
its required account-seed read guard. A missing seed still fails closed.
Already-injected virtual-screen sources are rejected instead of being accepted
as a restoration baseline.

`ADDITIONS` is empty. The build recipe no longer registers the screen profile,
emulation/input headers or six virtual-profile native tests. The frame build
file remains in the restoration inventory and returns its original source list.
Historical helper sources, probes and failed evidence are retained; removing a
build reference does not delete any old checkout file or account data.

Canvas/Audio, device/GPU, fonts/speech/media, locale and proxy policies are outside
this restoration. No account seed, source data, browser profile, sandbox or TLS
rule is changed by this screen recipe.

## Offline validation

```sh
python3 -B scripts/browser/fingerprint/screen/test_patch.py
```

The suite compares native render, widget, emulator, fullscreen, mouse/pointer,
touch, wheel, popup/select and AX source paths byte-for-byte with pinned upstream
input. It also reconstructs the complete macOS chain (product layer, then
controlled spawn; `macos_pipeline.py`) in memory from
the verified recorded baseline, checks the GN inventory, preserves other privacy
hooks, and verifies that old helper files are not scheduled for deletion. The
formatter runs only on strings; these tests do not build or launch Chromium.

## Runtime acceptance

After rebuilding, compare real `Screen`, `ScreenDetails`, DPR, viewport and
outer-window values with the current macOS display and native Chromium behavior.
Test ordinary mouse/AX actions, scrolling, resizing, browser zoom, moving between
displays when available, and entering/exiting native and page fullscreen in Main,
same-origin and true OOP frames. Keep readable CJK and existing fingerprint/proxy
regressions in the same dedicated fixtures, without visiting Claude services.

The retained `probe.js`, `probe.html` and `native_click_contract.js` contain
historical virtual-screen assumptions. Their old `supportedProfile`, fit and
fullscreen comparisons are not current native-screen acceptance criteria; raw
readings may still be useful, but new verdicts must compare the actual host
configuration and upstream coordinate behavior. Prior partial/failed runtime
results remain unchanged and are not upgraded by offline source checks.
