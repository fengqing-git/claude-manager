// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "third_party/blink/renderer/platform/account_fingerprint.h"

#include <array>
#include <bit>
#include <limits>

#include "base/numerics/checked_math.h"

namespace blink {
namespace {

uint32_t ReadComponent(base::span<const uint8_t> bytes) {
  if (bytes.size() == 2) {
    std::array<uint8_t, 2> value;
    base::span(value).copy_from(bytes);
    return std::bit_cast<uint16_t>(value);
  }
  std::array<uint8_t, 4> value;
  base::span(value).copy_from(bytes);
  return std::bit_cast<uint32_t>(value);
}

void WriteComponent(base::span<uint8_t> bytes, uint32_t bits) {
  if (bytes.size() == 2) {
    const auto value =
        std::bit_cast<std::array<uint8_t, 2>>(static_cast<uint16_t>(bits));
    bytes.copy_from(value);
  } else {
    const auto value = std::bit_cast<std::array<uint8_t, 4>>(bits);
    bytes.copy_from(value);
  }
}

uint8_t ProjectUnpremultipliedByte(uint8_t value,
                                   uint8_t alpha,
                                   uint32_t mask) {
  const unsigned premultiplied = (unsigned{value} * alpha + 127) / 255;
  unsigned projected = (premultiplied & ~1u) | mask;
  if (projected > alpha) {
    projected = alpha - 1;
  }
  // Keep the value on a representable premultiplied grid across PNG roundtrips.
  return static_cast<uint8_t>((projected * 255 + alpha / 2) / alpha);
}

bool IsVisibleFloatAlpha(uint32_t bits, unsigned component_bytes) {
  const uint32_t sign = component_bytes == 2 ? 0x8000u : 0x80000000u;
  const uint32_t exponent = component_bytes == 2 ? 0x7c00u : 0x7f800000u;
  return !(bits & sign) && bits != 0 && (bits & exponent) != exponent;
}

uint32_t ProjectFloat(uint32_t bits,
                      unsigned component_bytes,
                      bool normalized,
                      uint32_t mask) {
  const uint32_t exponent_mask = component_bytes == 2 ? 0x7c00u : 0x7f800000u;
  const uint32_t exponent = bits & exponent_mask;
  const uint32_t one = component_bytes == 2 ? 0x3c00u : 0x3f800000u;
  if (exponent == 0 || exponent == exponent_mask ||
      (normalized && bits == one)) {
    return bits;
  }
  return (bits & ~uint32_t{1}) | mask;
}

}  // namespace

bool AccountFingerprint::PerturbCanvasPixels(base::span<uint8_t> pixels,
                                             int width,
                                             int height,
                                             size_t row_bytes,
                                             AccountCanvasPixelFormat format,
                                             bool is_bgra,
                                             int origin_x,
                                             int origin_y) const {
  unsigned component_bytes;
  switch (format) {
    case AccountCanvasPixelFormat::kRgba8:
      component_bytes = 1;
      break;
    case AccountCanvasPixelFormat::kRgbaF16:
    case AccountCanvasPixelFormat::kRgbaF16Norm:
      component_bytes = 2;
      break;
    case AccountCanvasPixelFormat::kRgbaF32:
      component_bytes = 4;
      break;
    default:
      return false;
  }
  if (width <= 0 || height <= 0 || (is_bgra && component_bytes != 1)) {
    return false;
  }
  const size_t pixel_bytes = size_t{4} * component_bytes;
  const auto visible_row =
      base::CheckMul(static_cast<size_t>(width), pixel_bytes);
  const auto required = base::CheckAdd(
      base::CheckMul(static_cast<size_t>(height - 1), row_bytes), visible_row);
  if (!visible_row.IsValid() || row_bytes < visible_row.ValueOrDie() ||
      !required.IsValid() || required.ValueOrDie() > pixels.size()) {
    return false;
  }
  if (UsesNativeReadbacks()) {
    return true;
  }
  const std::array<size_t, 3> channels =
      is_bgra ? std::array<size_t, 3>{2, 1, 0} : std::array<size_t, 3>{0, 1, 2};
  for (int y = 0; y < height; ++y) {
    const int64_t global_y = static_cast<int64_t>(origin_y) + y;
    if (global_y < 0 || global_y > std::numeric_limits<uint32_t>::max()) {
      continue;
    }
    auto row = pixels.subspan(static_cast<size_t>(y) * row_bytes,
                              visible_row.ValueOrDie());
    uint32_t previous_block = std::numeric_limits<uint32_t>::max();
    std::array<uint8_t, 32> mask = {};
    for (int x = 0; x < width; ++x) {
      const int64_t global_x = static_cast<int64_t>(origin_x) + x;
      if (global_x < 0 || global_x > std::numeric_limits<uint32_t>::max()) {
        continue;
      }
      auto pixel =
          row.subspan(static_cast<size_t>(x) * pixel_bytes, pixel_bytes);
      const auto alpha =
          pixel.subspan(size_t{3} * component_bytes, component_bytes);
      if (component_bytes == 1
              ? alpha[0] == 0
              : !IsVisibleFloatAlpha(ReadComponent(alpha), component_bytes)) {
        continue;
      }
      const auto position = static_cast<uint32_t>(global_x);
      const uint32_t block = position / 8;
      if (block != previous_block) {
        mask = Mask(false, static_cast<uint32_t>(global_y), block);
        previous_block = block;
      }
      for (size_t channel = 0; channel < channels.size(); ++channel) {
        const uint32_t bit = mask[(position % 8) * 3 + channel] & 1u;
        if (component_bytes == 1) {
          auto& value = pixel[channels[channel]];
          value = ProjectUnpremultipliedByte(value, alpha[0], bit);
        } else {
          auto component = pixel.subspan(channels[channel] * component_bytes,
                                         component_bytes);
          WriteComponent(
              component,
              ProjectFloat(ReadComponent(component), component_bytes,
                           format == AccountCanvasPixelFormat::kRgbaF16Norm,
                           bit));
        }
      }
    }
  }
  return true;
}

}  // namespace blink
