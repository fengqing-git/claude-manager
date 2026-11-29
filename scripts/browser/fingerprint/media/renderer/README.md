# Native managed capture

This recipe applies only after private account configuration and only to local
DEVICE_VIDEO_CAPTURE / DEVICE_AUDIO_CAPTURE tracks. Remote WebRTC, WebAudio
created streams, display capture and system audio retain their native pipelines.
It adds no fake production source, permission override or network exception.

Native source formats and IDs still pass through Chromium's internal selection.
The logical fixed-output constraints are checked first; incompatible required
constraints reject, incompatible advanced groups are skipped, and device/group
constraints remain for normal selection. Existing source-size/fps guards remain.
VideoTrackAdapter's managed output stage uses fixed 640x480/30 settings separately.

Camera frames are center-cropped, materialized into owned pixels, converted from
the source transfer/gamut to sRGB through Skia, rotated/mirrored in actual pixels,
and converted to a fixed I420 SDR output (BT709 primaries/matrix, sRGB transfer,
full range). HDR inputs undergo SDR conversion/clipping; their HDR metadata and
physical metadata is not carried into the logical output. NV12 CPU frames and
mappable SharedImages use Chromium conversion/mapping; actual IOSurface drivers
and non-mappable inputs still need separate hardware acceptance.
A 30 Hz timer samples the latest genuine frame and duplicates content when
necessary, assigning new monotonically increasing timestamps/durations. Original
source frame counters still monitor physical liveness; stale content is not
replayed beyond two seconds. Last-track removal and source stop destroy the timer.
Non-mappable or unsupported frames fail the managed source rather than pass raw
frames through. Other browser hardware acceleration remains enabled.

Microphone tracks use AudioConverter's real resampling/channel mixer and a FIFO
to produce 48 kHz mono, 480-frame chunks. Native sample/channel initialization stays native. A private per-stream policy
selects renderer software AEC/NS/AGC and digital AGC only; system-wide AEC modes
reject, and unsupported ideals cannot probe physical AEC availability. Capture
does not change the device-wide macOS noise-reduction setting or hardware volume.
NoiseSuppression false disables this virtual/software layer only: built-in
hardware or existing OS upstream treatment remains part of the genuine signal. Timestamps/glitches follow the converted output. Discontinuities
reset buffered conversion; format mismatches stop the managed source. Disabled
tracks retain the existing native silence path after conversion. Capture content
is genuine, so physical/ambient signal characteristics are not fabricated.

Basic ImageCapture photos are encoded from the already-adapted camera track.
Photo settings/capabilities are fixed 640x480; PTZ, flash and physical photo controls
are unsupported. GrabFrame still follows the existing native frame path. The
existing account device-label alias is also applied to selectAudioOutput replies;
its original activation/permission flow is unchanged.

Integration: `scripts/browser/product_layers.py` applies `media.renderer.patch`
after rendering and adds its ADDITIONS. Platform production sources are
`mediastream/account_audio_capture.{h,cc}`; mediastream module sources are
`account_camera_capture.{h,cc}`, `account_capture_constraints.{h,cc}` and
`account_capture_capabilities.{h,cc}`, `account_audio_processing.cc`; imagecapture sources are
`account_capture_photo.{h,cc}`. Four `*_test.cc` files provide 18 native tests. The inline
`media/webrtc/account_capture_processing.h` needs no new source registration.
A standalone helper target must use inside_blink, the existing rendering-test
main/WTF initialization, media/Skia/libyuv and modules dependencies.

`verify_helpers.py` uses a VFS overlay and isolated output bundle. It does not
apply recipes, build Chromium, launch Core, grant devices or modify profiles.
Its native signal/frame/timer tests are distinct from actual Core acceptance.
The source-contract tests are likewise not browser execution evidence.

`probe.js` is a bounded async function expression, not a global installation.
Only `{fakeMediaAttested:true}` requests capture, and the external fixture must
independently attest its diagnostic fake flags and permissions. A global 24-second
budget bounds the run; all tracks/readers/frames are stopped/closed. Actual
AudioData from MediaStreamTrackProcessor supplies raw f32 samples and the capture
rate; no AudioContext metadata is used as a substitute. Video/Audio observations
also include read times, and stopped readers must report done before cancellation.
Missing API paths and rejected operations remain explicit. The driver must verify
real realms, IDs/capabilities/settings, raw frame cadence, PCM, PNG and lifecycle.
Actual physical drivers, Windows execution and Core integration remain separate
acceptance gates; this recipe and its synthetic helper tests do not prove them.
