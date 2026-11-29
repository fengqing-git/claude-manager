// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef THIRD_PARTY_BLINK_PUBLIC_PLATFORM_WEB_ACCOUNT_FINGERPRINT_H_
#define THIRD_PARTY_BLINK_PUBLIC_PLATFORM_WEB_ACCOUNT_FINGERPRINT_H_

#include <array>
#include <cstdint>

#include "third_party/blink/public/platform/web_common.h"

namespace blink {

class BLINK_PLATFORM_EXPORT WebAccountFingerprint {
 public:
  static void RequireConfiguration();
  // Returns false when the same configuration was already applied.
  static bool Configure(const std::array<uint8_t, 32>& seed,
                        unsigned algorithm_version = 1);

 private:
  WebAccountFingerprint() = delete;
};

}  // namespace blink

#endif  // THIRD_PARTY_BLINK_PUBLIC_PLATFORM_WEB_ACCOUNT_FINGERPRINT_H_
