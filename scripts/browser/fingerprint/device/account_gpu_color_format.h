// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef THIRD_PARTY_BLINK_RENDERER_PLATFORM_GRAPHICS_ACCOUNT_GPU_COLOR_FORMAT_H_
#define THIRD_PARTY_BLINK_RENDERER_PLATFORM_GRAPHICS_ACCOUNT_GPU_COLOR_FORMAT_H_

#include <array>
#include <bit>
#include <cstddef>
#include <cstdint>
#include <limits>
#include <span>

namespace blink {

enum class AccountGpuColorKind {
  kNone,
  kUnsigned8,
  kSigned8,
  kUnsigned16,
  kSigned16,
  kUnsigned32,
  kSigned32,
  kFloat16,
  kFloat32,
  kRgba2101010,
  kRgb9995,
};

struct AccountGpuColorFormat {
  AccountGpuColorKind kind = AccountGpuColorKind::kNone;
  unsigned channels = 0;
  unsigned color_channels = 0;
  unsigned component_bytes = 0;
  unsigned pixel_bytes = 0;

  constexpr explicit operator bool() const { return pixel_bytes != 0; }
};

constexpr AccountGpuColorFormat AccountGpuReadbackColorFormat(uint32_t format,
                                                              uint32_t type) {
  unsigned channels = 0, colors = 0;
  switch (format) {
    case 0x1903:
    case 0x1909:
      channels = colors = 1;
      break;  // RED, LUMINANCE.
    case 0x8227:
      channels = colors = 2;
      break;  // RG.
    case 0x1907:
      channels = colors = 3;
      break;  // RGB.
    case 0x1908:
      channels = 4;
      colors = 3;
      break;  // RGBA.
    case 0x190a:
      channels = 2;
      colors = 1;
      break;  // LUMINANCE_ALPHA.
    default:
      return {};  // Integer/depth/alpha-only values remain exact.
  }
  AccountGpuColorKind kind;
  unsigned bytes;
  switch (type) {
    case 0x1401:
      kind = AccountGpuColorKind::kUnsigned8;
      bytes = 1;
      break;
    case 0x1400:
      kind = AccountGpuColorKind::kSigned8;
      bytes = 1;
      break;
    case 0x1403:
      kind = AccountGpuColorKind::kUnsigned16;
      bytes = 2;
      break;
    case 0x1402:
      kind = AccountGpuColorKind::kSigned16;
      bytes = 2;
      break;
    case 0x1405:
      kind = AccountGpuColorKind::kUnsigned32;
      bytes = 4;
      break;
    case 0x1404:
      kind = AccountGpuColorKind::kSigned32;
      bytes = 4;
      break;
    case 0x140b:
    case 0x8d61:
      kind = AccountGpuColorKind::kFloat16;
      bytes = 2;
      break;
    case 0x1406:
      kind = AccountGpuColorKind::kFloat32;
      bytes = 4;
      break;
    case 0x8368:
      return format == 0x1908
                 ? AccountGpuColorFormat{AccountGpuColorKind::kRgba2101010, 4,
                                         3, 4, 4}
                 : AccountGpuColorFormat{};
    case 0x8c3e:
      return format == 0x1907
                 ? AccountGpuColorFormat{AccountGpuColorKind::kRgb9995, 3, 3, 4,
                                         4}
                 : AccountGpuColorFormat{};
    default:
      return {};  // Coarse packed formats keep their exact quantization.
  }
  return {kind, channels, colors, bytes, channels * bytes};
}

template <typename T>
T AccountGpuReadComponent(std::span<const uint8_t> bytes) {
  std::array<uint8_t, sizeof(T)> data;
  for (size_t index = 0; index < data.size(); ++index)
    data[index] = bytes[index];
  return std::bit_cast<T>(data);
}

template <typename T>
void AccountGpuWriteComponent(std::span<uint8_t> bytes, T value) {
  const auto data = std::bit_cast<std::array<uint8_t, sizeof(T)>>(value);
  for (size_t index = 0; index < data.size(); ++index)
    bytes[index] = data[index];
}

template <typename T>
void AccountGpuSetLowBit(std::span<uint8_t> bytes, uint32_t bit) {
  T value = AccountGpuReadComponent<T>(bytes);
  value = static_cast<T>((value & ~T{1}) | static_cast<T>(bit & 1u));
  AccountGpuWriteComponent(bytes, value);
}

inline void AccountGpuProjectPackedColor(std::span<uint8_t> pixel,
                                         AccountGpuColorKind kind,
                                         uint32_t mask) {
  uint32_t value = AccountGpuReadComponent<uint32_t>(pixel);
  const unsigned stride = kind == AccountGpuColorKind::kRgb9995 ? 9 : 10;
  for (unsigned channel = 0; channel < 3; ++channel) {
    const unsigned shift = channel * stride;
    if (kind == AccountGpuColorKind::kRgb9995 &&
        ((value >> shift) & 0x1ffu) == 0)
      continue;
    value = (value & ~(1u << shift)) | (((mask >> channel) & 1u) << shift);
  }
  AccountGpuWriteComponent(pixel, value);
}

inline void AccountGpuProjectColorPixel(std::span<uint8_t> pixel,
                                        AccountGpuColorFormat format,
                                        uint32_t mask) {
  if (format.kind >= AccountGpuColorKind::kRgba2101010) {
    AccountGpuProjectPackedColor(pixel, format.kind, mask);
    return;
  }
  for (unsigned channel = 0; channel < format.color_channels; ++channel) {
    auto component =
        pixel.subspan(channel * format.component_bytes, format.component_bytes);
    const uint32_t bit = (mask >> channel) & 1u;
    switch (format.kind) {
      case AccountGpuColorKind::kUnsigned8:
      case AccountGpuColorKind::kSigned8:
        AccountGpuSetLowBit<uint8_t>(component, bit);
        break;
      case AccountGpuColorKind::kUnsigned16:
      case AccountGpuColorKind::kSigned16:
        AccountGpuSetLowBit<uint16_t>(component, bit);
        break;
      case AccountGpuColorKind::kUnsigned32:
      case AccountGpuColorKind::kSigned32:
        AccountGpuSetLowBit<uint32_t>(component, bit);
        break;
      case AccountGpuColorKind::kFloat16: {
        uint16_t bits = AccountGpuReadComponent<uint16_t>(component);
        const uint16_t exponent = bits & 0x7c00;
        if (exponent != 0 && exponent != 0x7c00) {
          bits = static_cast<uint16_t>((bits & ~uint16_t{3}) |
                                       ((mask >> (channel * 2)) & 3u));
          AccountGpuWriteComponent(component, bits);
        }
        break;
      }
      case AccountGpuColorKind::kFloat32: {
        uint32_t bits = AccountGpuReadComponent<uint32_t>(component);
        const uint32_t exponent = bits & 0x7f800000;
        if (exponent != 0 && exponent != 0x7f800000) {
          bits = (bits & ~uint32_t{3}) | ((mask >> (channel * 2)) & 3u);
          AccountGpuWriteComponent(component, bits);
        }
        break;
      }
      default:
        break;
    }
  }
}

template <typename Account>
bool ApplyAccountGpuColorReadback(const Account& account,
                                  std::span<uint8_t> bytes,
                                  int width,
                                  int height,
                                  size_t row_bytes,
                                  size_t skipped_bytes,
                                  int64_t origin_x,
                                  int64_t origin_y,
                                  AccountGpuColorFormat format) {
  if (!format || width <= 0 || height <= 0 || skipped_bytes > bytes.size() ||
      static_cast<size_t>(width) >
          std::numeric_limits<size_t>::max() / format.pixel_bytes) {
    return false;
  }
  const size_t visible = static_cast<size_t>(width) * format.pixel_bytes;
  if (row_bytes < visible ||
      static_cast<size_t>(height - 1) >
          (std::numeric_limits<size_t>::max() - visible) / row_bytes) {
    return false;
  }
  const size_t required = static_cast<size_t>(height - 1) * row_bytes + visible;
  if (required > bytes.size() - skipped_bytes)
    return false;
  if (account.UsesNativeReadbacks())
    return true;
  const bool floating = format.kind == AccountGpuColorKind::kFloat16 ||
                        format.kind == AccountGpuColorKind::kFloat32;
  const unsigned pixels_per_mask = floating ? 4 : 8;
  for (int y = 0; y < height; ++y) {
    if (origin_y > std::numeric_limits<int64_t>::max() - y)
      continue;
    const int64_t global_y = origin_y + y;
    if (global_y < 0 || global_y > std::numeric_limits<uint32_t>::max())
      continue;
    uint32_t previous_block = std::numeric_limits<uint32_t>::max();
    uint32_t row_mask = 0;
    for (int x = 0; x < width; ++x) {
      if (origin_x > std::numeric_limits<int64_t>::max() - x)
        continue;
      const int64_t global_x = origin_x + x;
      if (global_x < 0 || global_x > std::numeric_limits<uint32_t>::max())
        continue;
      auto pixel =
          bytes.subspan(skipped_bytes + static_cast<size_t>(y) * row_bytes +
                            static_cast<size_t>(x) * format.pixel_bytes,
                        format.pixel_bytes);
      bool empty = true;
      for (uint8_t value : pixel)
        empty &= value == 0;
      if (empty)
        continue;
      const auto position = static_cast<uint32_t>(global_x);
      const uint32_t block = position / pixels_per_mask;
      if (block != previous_block) {
        row_mask = account.ProfileWord(
            0x47505531,
            (static_cast<uint32_t>(global_y) * 0x9e3779b9u) ^ block);
        previous_block = block;
      }
      const unsigned offset = (position % pixels_per_mask) * (floating ? 6 : 3);
      AccountGpuProjectColorPixel(pixel, format, row_mask >> offset);
    }
  }
  return true;
}

}  // namespace blink

#endif
