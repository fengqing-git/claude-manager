// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef THIRD_PARTY_BLINK_RENDERER_PLATFORM_GRAPHICS_ACCOUNT_GPU_READBACK_H_
#define THIRD_PARTY_BLINK_RENDERER_PLATFORM_GRAPHICS_ACCOUNT_GPU_READBACK_H_

#include "third_party/blink/renderer/platform/graphics/account_gpu_color_format.h"
#include "third_party/blink/renderer/platform/graphics/account_gpu_profile.h"

namespace blink {

constexpr AccountGpuColorFormat AccountGpuPboReadbackColorFormat(uint32_t format,
                                                                uint32_t type) {
  if (format == 0x1907 && type == 0x8c3b) {
    return {AccountGpuColorKind::kNone, 3, 0, 4, 4};
  }
  return AccountGpuReadbackColorFormat(format, type);
}

inline bool ApplyAccountGpuReadbackFormat(const AccountFingerprint& account,
                                          base::span<uint8_t> bytes,
                                          int width,
                                          int height,
                                          size_t row_bytes,
                                          size_t skipped_bytes,
                                          int64_t origin_x,
                                          int64_t origin_y,
                                          uint32_t format,
                                          uint32_t type) {
  if (format == 0x1908 && (type == 0x1401 || type == 0x1406)) {
    return ApplyAccountPackedGpuReadback(account, bytes, width, height,
                                         row_bytes, skipped_bytes, origin_x,
                                         origin_y, type == 0x1406);
  }
  return ApplyAccountGpuColorReadback(
      account, std::span<uint8_t>(bytes.data(), bytes.size()), width, height,
      row_bytes, skipped_bytes, origin_x, origin_y,
      AccountGpuReadbackColorFormat(format, type));
}

}  // namespace blink

#endif
