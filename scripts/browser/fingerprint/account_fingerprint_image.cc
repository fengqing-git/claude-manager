// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "third_party/blink/renderer/platform/graphics/account_fingerprint_image.h"

#include "base/check.h"
#include "third_party/blink/renderer/platform/account_fingerprint.h"
#include "third_party/skia/include/core/SkData.h"
#include "ui/gfx/skia_span_util.h"

namespace blink {

bool ApplyAccountFingerprintToPixmap(const SkPixmap& pixels,
                                     int origin_x,
                                     int origin_y) {
  const auto* fingerprint = CurrentAccountFingerprint();
  if (!fingerprint) {
    return true;
  }
  if (pixels.alphaType() == kPremul_SkAlphaType) {
    return false;
  }
  AccountCanvasPixelFormat format;
  switch (pixels.colorType()) {
    case kRGBA_8888_SkColorType:
    case kBGRA_8888_SkColorType:
      format = AccountCanvasPixelFormat::kRgba8;
      break;
    case kRGBA_F16_SkColorType:
      format = AccountCanvasPixelFormat::kRgbaF16;
      break;
    case kRGBA_F16Norm_SkColorType:
      format = AccountCanvasPixelFormat::kRgbaF16Norm;
      break;
    case kRGBA_F32_SkColorType:
      format = AccountCanvasPixelFormat::kRgbaF32;
      break;
    default:
      return true;
  }
  return fingerprint->PerturbCanvasPixels(
      gfx::SkPixmapToWritableSpan(pixels), pixels.width(), pixels.height(),
      pixels.rowBytes(), format, pixels.colorType() == kBGRA_8888_SkColorType,
      origin_x, origin_y);
}

bool CopyPixelsForAccountFingerprint(const SkPixmap& source,
                                     sk_sp<SkImage>* owned_copy) {
  CHECK(owned_copy);
  CHECK(!*owned_copy);
  const auto* fingerprint = CurrentAccountFingerprint();
  if (!fingerprint || fingerprint->UsesNativeReadbacks() ||
      (source.colorType() != kRGBA_8888_SkColorType &&
       source.colorType() != kBGRA_8888_SkColorType &&
       source.colorType() != kRGBA_F16_SkColorType &&
       source.colorType() != kRGBA_F16Norm_SkColorType &&
       source.colorType() != kRGBA_F32_SkColorType)) {
    return true;
  }
  const auto info = source.alphaType() == kPremul_SkAlphaType
                        ? source.info().makeAlphaType(kUnpremul_SkAlphaType)
                        : source.info();
  const size_t row_bytes = info.minRowBytes();
  const size_t size = info.computeByteSize(row_bytes);
  if (info.isEmpty() || SkImageInfo::ByteSizeOverflowed(size)) {
    return false;
  }
  auto storage = SkData::MakeUninitialized(size);
  if (!storage) {
    return false;
  }
  SkPixmap pixels(info, storage->writable_data(), row_bytes);
  if (!source.readPixels(info, pixels.writable_addr(), row_bytes, 0, 0) ||
      !ApplyAccountFingerprintToPixmap(pixels)) {
    return false;
  }
  *owned_copy = SkImages::RasterFromData(info, std::move(storage), row_bytes);
  return !!*owned_copy;
}

}  // namespace blink
