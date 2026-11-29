"""Separate logical fixed output constraints from native source negotiation."""
from .edits import include, once, within
M = "third_party/blink/renderer/modules/mediastream/"
PATHS = (M + "media_stream_constraints_util_video_device.cc", M + "media_stream_constraints_util_audio.cc")


def apply(path, source):
    anchor = "base/feature_list.h" if path == PATHS[1] else path.replace(".cc", ".h")
    source = include(source, anchor, M + "account_capture_constraints.h")
    source = include(source, anchor, "third_party/blink/public/common/fingerprinting/account_media_profile.h")
    if path == PATHS[0]:
        def edit(body):
            body = once(body, "const MediaConstraints& constraints,", "const MediaConstraints& requested_constraints,")
            body = once(body, "  DCHECK_GT(default_width, 0);", """  auto account_constraints = AccountMediaProfileConfigured()
      ? NormalizeAccountCaptureConstraints(requested_constraints, true)
      : AccountCaptureConstraints{requested_constraints, nullptr};
  if (account_constraints.failed) return VideoCaptureSettings(account_constraints.failed);
  const auto& constraints = account_constraints.constraints;
  DCHECK_GT(default_width, 0);""")
            return once(body, "  return result;", "  return AccountMediaProfileConfigured() ? AccountVideoCaptureSettings(result) : result;")
        return within(source, "VideoCaptureSettings SelectSettingsVideoDeviceCapture(", "base::expected<Vector<VideoCaptureSettings>, std::string>\nSelectEligibleSettingsVideoDeviceCapture(", edit)
    if path == PATHS[1]:
        def edit(body):
            body = once(body, "const MediaConstraints& constraints,", "const MediaConstraints& requested_constraints,")
            return once(body, "  if (capabilities.empty()) {", """  const bool account_microphone = AccountMediaProfileConfigured() &&
      stream_type == mojom::blink::MediaStreamType::DEVICE_AUDIO_CAPTURE;
  auto account_constraints = account_microphone
      ? NormalizeAccountCaptureConstraints(requested_constraints, false)
      : AccountCaptureConstraints{requested_constraints, nullptr};
  if (account_constraints.failed) return AudioCaptureSettings(account_constraints.failed);
  const auto& constraints = account_constraints.constraints;
  if (capabilities.empty()) {""")
        return within(source, "AudioCaptureSettings SelectSettingsAudioCapture(\n    const AudioDeviceCaptureCapabilities& capabilities,", "AudioCaptureSettings SelectSettingsAudioCapture(\n    blink::MediaStreamAudioSource* source,", edit)
    raise ValueError("Unknown logical capture constraint target")
