// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "third_party/blink/public/common/fingerprinting/account_profile_seed.h"

#include <cstddef>

#include "crypto/hmac.h"

namespace blink {

uint32_t AccountProfileWord(const std::array<uint8_t, 32>& seed,
                            uint32_t domain,
                            uint32_t index) {
  std::array<uint8_t, 24> message = {
      'C', 'M', 'P', 'R', 'O', 'F', 'I', 'L', 'E', 0, 0, 1};
  for (size_t offset = 0; offset < 4; ++offset) {
    message[12 + offset] = static_cast<uint8_t>(domain >> (24 - offset * 8));
    message[16 + offset] = static_cast<uint8_t>(index >> (24 - offset * 8));
  }
  const auto digest = crypto::hmac::SignSha256(seed, message);
  return (uint32_t{digest[0]} << 24) | (uint32_t{digest[1]} << 16) |
         (uint32_t{digest[2]} << 8) | uint32_t{digest[3]};
}

}  // namespace blink
