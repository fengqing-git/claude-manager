// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef THIRD_PARTY_BLINK_RENDERER_PLATFORM_ACCOUNT_DEVICE_PROFILE_H_
#define THIRD_PARTY_BLINK_RENDERER_PLATFORM_ACCOUNT_DEVICE_PROFILE_H_

#include <array>
#include <cstddef>
#include <cstdint>

#include "third_party/blink/renderer/platform/account_fingerprint.h"

namespace blink {

inline constexpr uint32_t kAccountCpuDomain = 0x43505531;

inline unsigned AccountHardwareConcurrency(const AccountFingerprint& account,
                                           unsigned available) {
  constexpr std::array<unsigned, 11> kCounts = {
      2, 4, 6, 8, 10, 12, 14, 16, 20, 24, 32};
  if (available <= 1) {
    return 1;
  }
  std::size_t count = 0;
  while (count < kCounts.size() && kCounts[count] <= available) {
    ++count;
  }
  return kCounts[account.ProfileWord(kAccountCpuDomain, 0) % count];
}

}  // namespace blink

#endif
