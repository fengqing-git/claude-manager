// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef THIRD_PARTY_BLINK_PUBLIC_COMMON_FINGERPRINTING_ACCOUNT_MEDIA_PROFILE_H_
#define THIRD_PARTY_BLINK_PUBLIC_COMMON_FINGERPRINTING_ACCOUNT_MEDIA_PROFILE_H_

#include <array>
#include <cstdint>
#include <string>
#include <string_view>

#include "third_party/blink/public/common/common_export.h"

namespace blink {

enum class AccountMediaDeviceKind { kAudioInput, kVideoInput, kAudioOutput };

inline constexpr int kAccountVideoWidth = 640;
inline constexpr int kAccountVideoHeight = 480;
inline constexpr int kAccountVideoFrameRate = 30;
inline constexpr int kAccountAudioSampleRate = 48000;
inline constexpr int kAccountAudioChannelCount = 1;
inline constexpr int kAccountAudioFramesPerBuffer = 480;

struct BLINK_COMMON_EXPORT AccountMediaProfileIds {
  std::array<std::string, 3> device_ids;
  std::string group_id;
  bool operator==(const AccountMediaProfileIds&) const = default;
};

BLINK_COMMON_EXPORT AccountMediaProfileIds
DeriveAccountMediaProfile(const std::array<uint8_t, 32>& seed);
BLINK_COMMON_EXPORT void ConfigureAccountMediaProfile(
    const std::array<uint8_t, 32>& seed);
BLINK_COMMON_EXPORT bool AccountMediaProfileConfigured();
BLINK_COMMON_EXPORT std::string AccountMediaRawDeviceId(
    AccountMediaDeviceKind kind);
BLINK_COMMON_EXPORT std::string AccountMediaRawGroupId();
BLINK_COMMON_EXPORT std::string_view AccountMediaDeviceLabel(
    AccountMediaDeviceKind kind);

}  // namespace blink

#endif
