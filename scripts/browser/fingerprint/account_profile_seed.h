// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef THIRD_PARTY_BLINK_PUBLIC_COMMON_FINGERPRINTING_ACCOUNT_PROFILE_SEED_H_
#define THIRD_PARTY_BLINK_PUBLIC_COMMON_FINGERPRINTING_ACCOUNT_PROFILE_SEED_H_

#include <array>
#include <cstdint>

#include "third_party/blink/public/common/common_export.h"

namespace blink {

BLINK_COMMON_EXPORT uint32_t AccountProfileWord(
    const std::array<uint8_t, 32>& seed, uint32_t domain, uint32_t index);

inline float AccountProfileMemory(uint32_t word, float available_gib) {
  if (available_gib < 8.0f) {
    return available_gib;
  }
  const unsigned count = available_gib >= 32.0f ? 3 :
                         available_gib >= 16.0f ? 2 : 1;
  return static_cast<float>(8u << (word % count));
}

}  // namespace blink

#endif
