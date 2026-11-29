// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef THIRD_PARTY_BLINK_RENDERER_PLATFORM_GRAPHICS_ACCOUNT_GPU_PROFILE_H_
#define THIRD_PARTY_BLINK_RENDERER_PLATFORM_GRAPHICS_ACCOUNT_GPU_PROFILE_H_

#include <array>
#include <bit>
#include <cstddef>
#include <cstdint>
#include <limits>

#include "base/containers/span.h"
#include "base/numerics/checked_math.h"
#include "third_party/blink/renderer/platform/account_fingerprint.h"

namespace blink {

inline constexpr uint32_t kAccountGpuDomain = 0x47505531;

inline bool ApplyAccountGpuReadback(const AccountFingerprint& account,
                                    base::span<uint8_t> bytes,
                                    int width,
                                    int height,
                                    size_t row_bytes,
                                    int64_t origin_x,
                                    int64_t origin_y,
                                    bool float_components) {
  if (width <= 0 || height <= 0) {
    return false;
  }
  const size_t pixel_bytes = float_components ? 16 : 4;
  const auto row_size = base::CheckMul(static_cast<size_t>(width), pixel_bytes);
  if (!row_size.IsValid() || row_bytes < row_size.ValueOrDie()) {
    return false;
  }
  const auto required = base::CheckAdd(
      base::CheckMul(static_cast<size_t>(height - 1), row_bytes), row_size);
  if (!required.IsValid() || required.ValueOrDie() > bytes.size()) {
    return false;
  }
  if (account.UsesNativeReadbacks()) {
    return true;
  }
  const unsigned pixels_per_mask = float_components ? 4 : 8;
  for (int y = 0; y < height; ++y) {
    const auto checked_y = base::CheckAdd(origin_y, static_cast<int64_t>(y));
    if (!checked_y.IsValid()) {
      continue;
    }
    const int64_t global_y = checked_y.ValueOrDie();
    if (global_y < 0 || global_y > std::numeric_limits<uint32_t>::max()) {
      continue;
    }
    auto row = bytes.subspan(static_cast<size_t>(y) * row_bytes,
                             row_size.ValueOrDie());
    uint32_t previous_block = std::numeric_limits<uint32_t>::max();
    uint32_t mask = 0;
    for (int x = 0; x < width; ++x) {
      const auto checked_x = base::CheckAdd(origin_x, static_cast<int64_t>(x));
      if (!checked_x.IsValid()) {
        continue;
      }
      const int64_t global_x = checked_x.ValueOrDie();
      if (global_x < 0 || global_x > std::numeric_limits<uint32_t>::max()) {
        continue;
      }
      auto pixel =
          row.subspan(static_cast<size_t>(x) * pixel_bytes, pixel_bytes);
      bool empty = true;
      for (uint8_t value : pixel) {
        empty &= value == 0;
      }
      if (empty) {
        continue;
      }
      const uint32_t position = static_cast<uint32_t>(global_x);
      const uint32_t block = position / pixels_per_mask;
      if (block != previous_block) {
        mask = account.ProfileWord(
            kAccountGpuDomain,
            (static_cast<uint32_t>(global_y) * 0x9e3779b9u) ^ block);
        previous_block = block;
      }
      const unsigned offset = position % pixels_per_mask;
      for (unsigned channel = 0; channel < 3; ++channel) {
        if (!float_components) {
          const unsigned shift = offset * 3 + channel;
          pixel[channel] = static_cast<uint8_t>((pixel[channel] & 0xfe) |
                                                ((mask >> shift) & 1u));
          continue;
        }
        auto component = pixel.subspan(size_t{channel} * 4, size_t{4});
        std::array<uint8_t, 4> component_bytes;
        base::span(component_bytes).copy_from(component);
        uint32_t bits = std::bit_cast<uint32_t>(component_bytes);
        const uint32_t exponent = bits & 0x7f800000;
        if (exponent == 0 || exponent == 0x7f800000) {
          continue;
        }
        const unsigned shift = offset * 6 + channel * 2;
        bits = (bits & ~uint32_t{3}) | ((mask >> shift) & 3u);
        component_bytes = std::bit_cast<std::array<uint8_t, 4>>(bits);
        component.copy_from(component_bytes);
      }
    }
  }
  return true;
}

inline bool ApplyAccountPackedGpuReadback(const AccountFingerprint& account,
                                          base::span<uint8_t> bytes,
                                          int width,
                                          int height,
                                          size_t row_bytes,
                                          size_t skipped_bytes,
                                          int64_t origin_x,
                                          int64_t origin_y,
                                          bool float_components) {
  if (width <= 0 || height <= 0 || skipped_bytes > bytes.size()) {
    return false;
  }
  const auto visible_row = base::CheckMul(static_cast<size_t>(width),
                                          size_t{float_components ? 16u : 4u});
  const auto required = base::CheckAdd(
      base::CheckMul(static_cast<size_t>(height - 1), row_bytes), visible_row);
  if (!visible_row.IsValid() || row_bytes < visible_row.ValueOrDie() ||
      !required.IsValid() ||
      required.ValueOrDie() > bytes.size() - skipped_bytes) {
    return false;
  }
  if (account.UsesNativeReadbacks()) {
    return true;
  }
  auto image = bytes.subspan(skipped_bytes);
  for (int y = 0; y < height; ++y) {
    const auto global_y = base::CheckAdd(origin_y, static_cast<int64_t>(y));
    if (!global_y.IsValid()) {
      continue;
    }
    if (!ApplyAccountGpuReadback(
            account,
            image.subspan(static_cast<size_t>(y) * row_bytes,
                          visible_row.ValueOrDie()),
            width, 1, visible_row.ValueOrDie(), origin_x, global_y.ValueOrDie(),
            float_components)) {
      return false;
    }
  }
  return true;
}

}  // namespace blink

#endif
