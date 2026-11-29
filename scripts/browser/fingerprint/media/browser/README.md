# Browser virtual-device routing

`patch.py` declares seven pinned source targets and three additions. It never
edits a checkout, compiles Chromium, opens hardware, or touches account data.
The common profile must be configured through the existing private seed bridge
before the browser handles media requests; root owns that integration and GN.

## Internal backing devices

The complete physical cache stays unchanged so OS enumeration, removed-device
handling, and native permission UI retain actual device identity. Ordinary
`MediaDevicesManager` consumer callbacks receive at most one physical backing
device per kind. `RankDevices` first applies Chromium's existing camera and
microphone preferences using its full private snapshot, remembers the preferred
backing under a lock, then filters to one. A private enumeration flag preserves
the full snapshot only until that ranking step; the existing public method
signature is unchanged. Audio output follows the real system default.

The selected physical raw ID is still used by OS capture and stream opening.
Missing hardware stays missing. The new code adds no fake-device switch, image,
audio generator, permission override, network allowance, or secret argument.

## Public identities and selection

All renderer-facing enumeration, public InputDeviceInfo capabilities, stream
metadata, internal selection capabilities, audio-output selection, and reverse
HMAC lookups use kind-aware virtual identities. Chromium's existing origin,
device, and per-document group salts still apply. Explicit virtual device IDs
resolve to the remembered real default; raw/hashed physical device IDs do not.
The standard audio `default` selector remains an alias for that one default.
The separate `communications` entry is not publicly exposed or selectable as an
extra device. Generic labels, aggregate group semantics, and disabled PTZ/facing
metadata agree between enumeration and returned streams. Stock permission,
speaker-selection, transient-activation, and session authorization checks remain.

Public InputDeviceInfo capabilities describe 640x480@30 video and 48 kHz mono
audio with 480-frame output blocks. Internal `GetVideoInputCapabilities`,
`GetAllVideoInputDeviceFormats`, `GetAvailableVideoInputDeviceFormats`, and
`GetAudioInputCapabilities` keep real formats/AudioParameters for native source
negotiation; their IDs/groups are virtual. The mojom explicitly marks these as
implementation-only data, which the renderer integration must keep out of JS.
`MediaStreamDevice.input` likewise retains native parameters for actual adapters.

Real backing IDs are retained when requests reuse existing capture sessions.
Removal and reuse compare those IDs before matching a virtual public identity,
so removing a hidden physical device cannot stop or reuse an unrelated stream.

Device-change notifications use virtual presence changes, or stock salt reset,
rather than the count/name of hidden physical devices. Managed video does not
wait for Chromium's physical group-ID heuristic because its virtual group is
already known; this preserves a genuine empty-to-present notification without
emitting an extra event when the native heuristic later fills in group IDs.

## Verification and remaining acceptance

```sh
python3 -B scripts/browser/fingerprint/media/browser/test_patch.py
```

These source tests verify pinned anchors, unmanaged branches, preferences,
permission preservation, physical session ownership, and distinct public/native
capability paths. They do not establish actual capture or browser acceptance.
The supplied common and browser native tests must be registered and executed
by root, together with real three-account permission/capture/constraint/restart
tests, hidden-device hotplug, salt reset, default output routing, and missing
hardware behavior. Renderer capture adaptation and ImageCapture remain a
separate required integration; installing this routing layer alone would leave
the virtual-output contract incomplete.
