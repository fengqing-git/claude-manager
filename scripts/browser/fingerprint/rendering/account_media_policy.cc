// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "third_party/blink/renderer/modules/mediastream/account_media_policy.h"

#include <cstdint>
#include <string_view>

#include "base/strings/stringprintf.h"
#include "third_party/blink/renderer/platform/account_fingerprint.h"

namespace blink {

String AccountMediaDeviceLabel(const AccountFingerprint& account,
                                const String& device_id,
                                mojom::blink::MediaDeviceType type,
                                const String& original_label) {
  if (original_label.empty()) {
    return original_label;
  }
  if (device_id.empty()) {
    return String();
  }
  const char* category = nullptr;
  switch (type) {
    case mojom::blink::MediaDeviceType::kMediaAudioInput:
      category = "Microphone";
      break;
    case mojom::blink::MediaDeviceType::kMediaVideoInput:
      category = "Camera";
      break;
    case mojom::blink::MediaDeviceType::kMediaAudioOutput:
      category = "Speaker";
      break;
    default:
      return String();
  }
  uint32_t key = 2166136261U ^ static_cast<uint32_t>(type);
  for (unsigned char character : device_id.substr(0, 1024).Utf8()) {
    key = (key ^ character) * 16777619U;
  }
  constexpr uint32_t kMediaDomain = 0x4d454431;
  return String::FromUtf8(base::StringPrintf(
      "%s %08x%08x", category, account.ProfileWord(kMediaDomain, key),
      account.ProfileWord(kMediaDomain, key ^ 0x80000000U)));
}

}  // namespace blink
