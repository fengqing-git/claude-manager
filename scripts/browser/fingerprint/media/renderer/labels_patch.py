"""Use the existing stable output-device alias on the selection reply as well."""
from .edits import include, once, within
M = "third_party/blink/renderer/modules/mediastream/"
PATHS = (M + "media_devices.cc",)


def apply(path, source):
    if path not in PATHS:
        raise ValueError("Unknown managed output selection target")
    for header in (M + "account_media_policy.h", "third_party/blink/renderer/platform/account_fingerprint.h"):
        marker = '#include "' + header + '"'
        if marker not in source:
            source = include(source, M + "media_devices.h", header)
        elif source.count(marker) != 1:
            raise ValueError("Ambiguous existing account media label header")
    start = "void MediaDevices::OnSelectAudioOutputResult("
    begin = source.index(start)
    end = source.index("\n}", begin) + 2
    body = source[begin:end]
    body = once(body, "  if (result->status == mojom::blink::AudioOutputStatus::kSuccess) {", """  if (result->status == mojom::blink::AudioOutputStatus::kSuccess) {
    const String device_id = String::FromUtf8(result->device_info.device_id);
    String device_label = String::FromUtf8(result->device_info.label);
    if (const auto* account = CurrentAccountFingerprint()) {
      device_label = AccountMediaDeviceLabel(*account, device_id,
          mojom::blink::MediaDeviceType::kMediaAudioOutput, device_label);
    }""")
    body = once(body, "        String::FromUtf8(result->device_info.device_id),\n        String::FromUtf8(result->device_info.label),",
                "        device_id, device_label,")
    return source[:begin] + body + source[end:]
