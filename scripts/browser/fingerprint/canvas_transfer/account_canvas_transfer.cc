// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "third_party/blink/renderer/platform/graphics/account_canvas_transfer.h"

#include <vector>

#include "base/numerics/checked_math.h"
#include "media/base/video_frame.h"
#include "third_party/blink/renderer/platform/account_fingerprint.h"
#include "third_party/blink/renderer/platform/graphics/account_fingerprint_image.h"
#include "third_party/blink/renderer/platform/graphics/unaccelerated_static_bitmap_image.h"
#include "third_party/skia/include/core/SkBitmap.h"
#include "ui/gfx/skia_span_util.h"
namespace blink {
scoped_refptr<StaticBitmapImage> AccountCanvasExportSnapshot(
    scoped_refptr<StaticBitmapImage> source) {
  if (!source) {
    return source;
  }
  const auto* fingerprint = CurrentAccountFingerprint();
  if (!fingerprint || fingerprint->UsesNativeReadbacks()) {
    return source;
  }
  auto paint = source->PaintImageForCurrentFrame();
  const auto info = paint.GetSkImageInfo();
  if (info.isEmpty()) {
    return nullptr;
  }
  switch (info.colorType()) {
    case kRGBA_8888_SkColorType:
    case kBGRA_8888_SkColorType:
    case kRGBA_F16_SkColorType:
    case kRGBA_F16Norm_SkColorType:
    case kRGBA_F32_SkColorType:
      break;
    default:
      return nullptr;
  }
  SkBitmap original;
  if (!original.tryAllocPixels(info) ||
      !paint.readPixels(info, original.getPixels(), original.rowBytes(), 0,
                        0)) {
    return nullptr;
  }
  sk_sp<SkImage> protected_pixels;
  if (!CopyPixelsForAccountFingerprint(original.pixmap(), &protected_pixels) ||
      !protected_pixels) {
    return nullptr;
  }
  // The projection works on straight alpha; retain the source's public storage
  // representation and let existing consumers perform their normal conversion.
  if (protected_pixels->alphaType() != info.alphaType()) {
    SkBitmap restored;
    if (!restored.tryAllocPixels(info) ||
        !protected_pixels->readPixels(nullptr, restored.pixmap(), 0, 0)) {
      return nullptr;
    }
    restored.setImmutable();
    protected_pixels = restored.asImage();
  }
  auto result = UnacceleratedStaticBitmapImage::Create(
      std::move(protected_pixels), source->Orientation(),
      source->GetHdrMetadata());
  if (result) {
    result->SetOriginClean(source->OriginClean());
    result->SetAccountCanvasOrigin(gfx::Point());
  }
  return result;
}
scoped_refptr<StaticBitmapImage> AccountCanvasFrameSnapshot(
    scoped_refptr<StaticBitmapImage> source) {
  const auto* fingerprint = CurrentAccountFingerprintIfConfigured();
  if (!source || !source->AccountCanvasOrigin() ||
      (fingerprint && fingerprint->UsesNativeReadbacks())) {
    return source;
  }
  const auto paint = source->PaintImageForCurrentFrame();
  auto info = paint.GetSkImageInfo();
  if (info.alphaType() == kPremul_SkAlphaType) {
    info = info.makeAlphaType(kUnpremul_SkAlphaType);
  }
  SkBitmap pixels;
  if (!pixels.tryAllocPixels(info) ||
      !paint.readPixels(info, pixels.getPixels(), pixels.rowBytes(), 0, 0)) {
    return nullptr;
  }
  pixels.setImmutable();
  auto result = UnacceleratedStaticBitmapImage::Create(
      pixels.asImage(), source->Orientation(), source->GetHdrMetadata());
  if (result) {
    result->SetOriginClean(source->OriginClean());
    result->SetAccountCanvasOrigin(source->AccountCanvasOrigin());
  }
  return result;
}
bool AccountCanvasExportReadback(const SkPixmap& pixels,
                                 size_t available_bytes,
                                 std::optional<gfx::Point> origin,
                                 bool opaque_x) {
  if (!origin) {
    return true;
  }
  const auto info = pixels.info();
  if (!media::IsAccountCanvasOriginValid(*origin) ||
      !CurrentAccountFingerprint() || info.isEmpty() || !pixels.addr() ||
      pixels.rowBytes() < info.minRowBytes() ||
      (pixels.alphaType() != kUnpremul_SkAlphaType &&
       pixels.alphaType() != kOpaque_SkAlphaType))
    return false;
  const auto size = info.computeByteSize(pixels.rowBytes());
  if (SkImageInfo::ByteSizeOverflowed(size) || size > available_bytes)
    return false;
  const auto type = pixels.colorType();
  if (type != kRGBA_8888_SkColorType && type != kBGRA_8888_SkColorType &&
      type != kRGBA_F16_SkColorType && type != kRGBA_F16Norm_SkColorType &&
      type != kRGBA_F32_SkColorType) {
    return false;
  }
  if (!opaque_x) {
    return ApplyAccountFingerprintToPixmap(pixels, origin->x(), origin->y());
  }
  if (type != kRGBA_8888_SkColorType && type != kBGRA_8888_SkColorType) {
    return false;
  }
  const auto bytes = gfx::SkPixmapToWritableSpan(pixels);
  std::vector<uint8_t> working(info.minRowBytes());
  for (int y = 0; y < pixels.height(); ++y) {
    auto row = bytes.subspan(static_cast<size_t>(y) * pixels.rowBytes(),
                             info.minRowBytes());
    base::span(working).copy_from(row);
    for (size_t index = 3; index < working.size(); index += 4) {
      working[index] = 255;
    }
    int global_y;
    if (!base::CheckAdd(origin->y(), y).AssignIfValid(&global_y)) {
      return false;
    }
    SkPixmap projected(info.makeWH(info.width(), 1), working.data(),
                       info.minRowBytes());
    if (!ApplyAccountFingerprintToPixmap(projected, origin->x(), global_y)) {
      return false;
    }
    for (size_t index = 0; index < working.size(); index += 4) {
      row.subspan(index, 3u).copy_from(base::span(working).subspan(index, 3u));
    }
  }
  return true;
}
void AccountCanvasTagVideoSnapshot(StaticBitmapImage* image,
                                   const media::VideoFrame& frame) {
  if (!image || !frame.metadata().account_canvas_origin) {
    return;
  }
  std::optional<gfx::Point> origin;
  if (image->GetSize() == frame.visible_rect().size() &&
      frame.metadata().transformation.value_or(media::kNoTransformation) ==
          media::kNoTransformation) {
    origin = media::OffsetAccountCanvasOrigin(
        *frame.metadata().account_canvas_origin, frame.visible_rect().origin());
  }
  image->SetAccountCanvasOrigin(origin.value_or(gfx::Point()));
}
}  // namespace blink
