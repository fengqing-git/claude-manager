// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef THIRD_PARTY_BLINK_RENDERER_PLATFORM_AUDIO_ACCOUNT_AUDIO_READBACK_H_
#define THIRD_PARTY_BLINK_RENDERER_PLATFORM_AUDIO_ACCOUNT_AUDIO_READBACK_H_

#include <bit>
#include <cstdint>
#include <limits>

#include "base/memory/raw_ptr.h"
#include "third_party/blink/renderer/platform/account_fingerprint.h"

namespace blink {

inline constexpr uint32_t kAccountAnalyserTimeDomain = 0x41544d31;
inline constexpr uint32_t kAccountAnalyserFrequencyDomain = 0x41465131;

class AccountAudioReadback {
 public:
  AccountAudioReadback(const AccountFingerprint* account, uint32_t domain)
      : account_(account), domain_(domain) {}

  float Apply(float value, uint32_t index) {
    static_assert(sizeof(float) == sizeof(uint32_t));
    static_assert(std::numeric_limits<float>::is_iec559);
    const uint32_t bits = std::bit_cast<uint32_t>(value);
    const uint32_t exponent = bits & 0x7f800000;
    if (!account_ || account_->UsesNativeReadbacks() || exponent == 0 ||
        exponent == 0x7f800000) {
      return value;
    }
    const uint32_t block = index / 16;
    if (block != previous_block_) {
      mask_ = account_->ProfileWord(domain_, block);
      previous_block_ = block;
    }
    return std::bit_cast<float>((bits & ~uint32_t{3}) |
                                ((mask_ >> ((index % 16) * 2)) & 3u));
  }

 private:
  const raw_ptr<const AccountFingerprint> account_;
  const uint32_t domain_;
  uint32_t previous_block_ = std::numeric_limits<uint32_t>::max();
  uint32_t mask_ = 0;
};

}  // namespace blink

#endif
