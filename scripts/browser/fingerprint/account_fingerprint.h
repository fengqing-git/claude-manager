// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef THIRD_PARTY_BLINK_RENDERER_PLATFORM_ACCOUNT_FINGERPRINT_H_
#define THIRD_PARTY_BLINK_RENDERER_PLATFORM_ACCOUNT_FINGERPRINT_H_

#include <array>
#include <cstddef>
#include <cstdint>

#include "base/containers/span.h"
#include "third_party/blink/renderer/platform/platform_export.h"

namespace blink {

enum class AccountCanvasPixelFormat {
  kRgba8,
  kRgbaF16,
  kRgbaF16Norm,
  kRgbaF32
};

class PLATFORM_EXPORT AccountFingerprint {
 public:
  static constexpr unsigned kAlgorithmVersion = 1;

  explicit AccountFingerprint(const std::array<uint8_t, 32>& seed,
                              unsigned algorithm_version = 1);

  unsigned algorithm_version() const { return algorithm_version_; }
  bool UsesNativeReadbacks() const { return algorithm_version_ == 2; }

  uint32_t ProfileWord(uint32_t domain, uint32_t index) const;

  bool PerturbOpaqueRgba8(base::span<uint8_t> pixels,
                          int width,
                          int height,
                          size_t row_bytes,
                          bool is_bgra,
                          int origin_x = 0,
                          int origin_y = 0) const;
  // `first_frame` places a chunk in its rendering, so chunks and one whole
  // buffer agree sample for sample.
  bool PerturbAudio(base::span<float> samples,
                    uint32_t channel,
                    uint64_t first_frame = 0) const;
  bool PerturbCanvasPixels(base::span<uint8_t> pixels,
                           int width,
                           int height,
                           size_t row_bytes,
                           AccountCanvasPixelFormat format,
                           bool is_bgra = false,
                           int origin_x = 0,
                           int origin_y = 0) const;

 private:
  std::array<uint8_t, 32> Mask(bool audio,
                               uint32_t first,
                               uint32_t second) const;

  const std::array<uint8_t, 32> seed_;
  const unsigned algorithm_version_;
};

// The account profile; a fixed neutral profile while a process that requires
// one has not received it; null where no profile is required. Never aborts.
PLATFORM_EXPORT const AccountFingerprint* CurrentAccountFingerprint();
// Same as CurrentAccountFingerprint(); kept for call sites that also run during
// platform initialization, before configuration is required.
PLATFORM_EXPORT const AccountFingerprint*
CurrentAccountFingerprintIfConfigured();

}  // namespace blink

#endif  // THIRD_PARTY_BLINK_RENDERER_PLATFORM_ACCOUNT_FINGERPRINT_H_
