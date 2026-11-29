"""Publish only the output format that the native capture adapters actually produce."""
from .edits import include, once, within
M = "third_party/blink/renderer/modules/mediastream/"
PATHS = (M + "input_device_info.cc", M + "media_stream_track_impl.cc", M + "user_media_processor.cc", M + "media_stream_constraints_util.cc")


def apply(path, source):
    source = include(source, path.replace(".cc", ".h"), M + "account_capture_capabilities.h")
    source = include(source, path.replace(".cc", ".h"), "third_party/blink/public/common/fingerprinting/account_media_profile.h")
    if path == PATHS[0]:
        return within(source, "MediaTrackCapabilities* InputDeviceInfo::getCapabilities() const {", "}  // namespace blink",
            lambda body: once(body, "  return capabilities;\n}", """  if (AccountMediaProfileConfigured()) {
    AccountCaptureCapabilities(capabilities, DeviceType() == mojom::blink::MediaDeviceType::kMediaVideoInput);
  }
  return capabilities;
}"""))
    if path == PATHS[1]:
        return within(source, "MediaTrackCapabilities* MediaStreamTrackImpl::getCapabilities() const {",
                      "MediaTrackConstraints* MediaStreamTrackImpl::getConstraints() const {",
            lambda body: once(body, "  return capabilities;", """  if (IsAccountCamera(component_.Get())) AccountCaptureCapabilities(capabilities, true);
  if (IsAccountMicrophone(component_.Get())) AccountCaptureCapabilities(capabilities, false);
  return capabilities;"""))
    if path == PATHS[2]:
        return once(source, "  source->SetCapabilities(capabilities);", """  if (AccountMediaProfileConfigured() && device.type == mojom::blink::MediaStreamType::DEVICE_AUDIO_CAPTURE)
    AccountCapturePlatformCapabilities(capabilities, false);
  source->SetCapabilities(capabilities);""")
    if path == PATHS[3]:
        return within(source, "MediaStreamSource::Capabilities ComputeCapabilitiesForVideoSource(", "}  // namespace blink",
            lambda body: once(body, "  return capabilities;", """  if (AccountMediaProfileConfigured() && is_device_capture)
    AccountCapturePlatformCapabilities(capabilities, true);
  return capabilities;"""))
    raise ValueError("Unknown public capture capability target")
