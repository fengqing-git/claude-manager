# Shared virtual media profile

The additions are C++ helpers for the browser and renderer. They do not edit a
checkout, initialize themselves from environment/command-line values, request
permissions, open hardware, or create fake signals.

The root integrator must register the public header and common implementation
in their existing Blink GN inventories, register the supplied native tests,
and call `blink::ConfigureAccountMediaProfile(seed)` from both existing private
browser and renderer seed initialization paths before media APIs are usable.
No raw seed is retained by this helper. A second configuration may repeat the
same seed; replacing an already configured identity is a fatal error.

The shared header is
`third_party/blink/public/common/fingerprinting/account_media_profile.h`.
It exports:

- `AccountMediaDeviceKind::{kAudioInput,kVideoInput,kAudioOutput}`.
- `ConfigureAccountMediaProfile(const std::array<uint8_t,32>&)` and
  `AccountMediaProfileConfigured()`.
- `AccountMediaRawDeviceId(kind)`, `AccountMediaRawGroupId()`, and generic
  `AccountMediaDeviceLabel(kind)` (`Microphone`, `Camera`, `Speakers`).
- `DeriveAccountMediaProfile(seed)` for deterministic profile derivation and
  native verification, returning only three derived device IDs and a group ID.
- `kAccountVideoWidth=640`, `kAccountVideoHeight=480`,
  `kAccountVideoFrameRate=30`, `kAccountAudioSampleRate=48000`,
  `kAccountAudioChannelCount=1`, `kAccountAudioFramesPerBuffer=480`.

IDs are HMAC-SHA256 with a separate versioned media domain and per-kind purpose.
The aggregate group represents the virtual adapter, not a claim that physical
backing devices share an OS group. Browser code applies Chromium's existing
origin/device/group salts before returning identifiers to a renderer. Document
group salt and permission-dependent device-ID behavior are deliberately kept.

The fixed values describe virtual capture output. The separate renderer/capture
integration must actually convert real video and audio, validate constraints,
and supply matching settings/capabilities and ImageCapture output. These helpers
alone do not establish that actual output adaptation or runtime isolation works.
