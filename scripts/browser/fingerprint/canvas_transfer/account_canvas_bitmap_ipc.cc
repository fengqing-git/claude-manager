// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "third_party/blink/renderer/core/messaging/account_canvas_bitmap_ipc.h"

#include <cmath>
#include <cstring>

#include "base/compiler_specific.h"
#include "base/containers/span.h"
#include "media/base/limits.h"
#include "media/base/video_frame_metadata.h"
#include "mojo/public/cpp/base/big_buffer.h"
#include "third_party/blink/renderer/platform/graphics/unaccelerated_static_bitmap_image.h"
#include "third_party/skia/include/core/SkBitmap.h"
#include "third_party/skia/include/core/SkColorSpace.h"
#include "third_party/skia/include/core/SkData.h"
namespace blink {
namespace {
constexpr size_t kMaxPixelBytes = 512u * 1024u * 1024u;
constexpr size_t kMaxColorSpaceBytes = 4096;
bool ValidColorSpace(const SkColorSpace& color_space) {
  skcms_TransferFunction fn;
  color_space.transferFn(&fn);
  for (float value : {fn.g, fn.a, fn.b, fn.c, fn.d, fn.e, fn.f}) {
    if (!std::isfinite(value)) {
      return false;
    }
  }
  skcms_Matrix3x3 matrix;
  if (!color_space.toXYZD50(&matrix)) {
    return false;
  }
  for (const auto& row : matrix.vals) {
    for (float value : row) {
      if (!std::isfinite(value)) {
        return false;
      }
    }
  }
  return true;
}
bool SupportedType(uint32_t type) {
  switch (type) {
    case kRGBA_8888_SkColorType:
    case kBGRA_8888_SkColorType:
    case kRGBA_F16_SkColorType:
    case kRGBA_F16Norm_SkColorType:
    case kRGBA_F32_SkColorType:
      return true;
    default:
      return false;
  }
}
bool SupportedAlpha(uint32_t type) {
  return type == kOpaque_SkAlphaType || type == kPremul_SkAlphaType ||
         type == kUnpremul_SkAlphaType;
}
bool Supported(const SkImageInfo& info) {
  if (info.isEmpty() || info.width() > media::limits::kMaxDimension ||
      info.height() > media::limits::kMaxDimension ||
      SkImageInfo::ByteSizeOverflowed(info.computeMinByteSize()) ||
      info.computeMinByteSize() > kMaxPixelBytes) {
    return false;
  }
  return SupportedType(info.colorType()) && SupportedAlpha(info.alphaType());
}
}  // namespace
mojom::blink::SerializedStaticBitmapImagePtr SerializeAccountCanvasBitmap(
    scoped_refptr<StaticBitmapImage> image) {
  if (!image || !image->OriginClean() || !image->AccountCanvasOrigin() ||
      !media::IsAccountCanvasOriginValid(*image->AccountCanvasOrigin())) {
    return nullptr;
  }
  const auto paint = image->PaintImageForCurrentFrame();
  const auto info = paint.GetSkImageInfo();
  if (!Supported(info)) {
    return nullptr;
  }
  auto wire = mojom::blink::AccountCanvasBitmap::New();
  wire->width = info.width();
  wire->height = info.height();
  wire->color_type = info.colorType();
  wire->alpha_type = info.alphaType();
  if (info.colorSpace()) {
    if (!ValidColorSpace(*info.colorSpace())) {
      return nullptr;
    }
    auto serialized = info.colorSpace()->serialize();
    if (!serialized || !serialized->size() ||
        serialized->size() > kMaxColorSpaceBytes) {
      return nullptr;
    }
    wire->color_space.append_range(UNSAFE_TODO(base::span(
        static_cast<const uint8_t*>(serialized->data()), serialized->size())));
  }
  wire->pixel_data = mojo_base::BigBuffer(info.computeMinByteSize());
  if (!paint.readPixels(info, wire->pixel_data.data(), info.minRowBytes(), 0,
                        0)) {
    return nullptr;
  }
  wire->origin = *image->AccountCanvasOrigin();
  wire->orientation = static_cast<uint32_t>(image->Orientation().Orientation());
  wire->hdr_metadata = image->GetHdrMetadata();
  return mojom::blink::SerializedStaticBitmapImage::NewAccountCanvasBitmap(
      std::move(wire));
}
scoped_refptr<StaticBitmapImage> DeserializeAccountCanvasBitmap(
    const mojom::blink::AccountCanvasBitmap& wire) {
  if (!media::IsAccountCanvasOriginValid(wire.origin) || !wire.width ||
      !wire.height || wire.width > media::limits::kMaxDimension ||
      wire.height > media::limits::kMaxDimension ||
      !SupportedType(wire.color_type) || !SupportedAlpha(wire.alpha_type) ||
      wire.color_space.size() > kMaxColorSpaceBytes ||
      wire.orientation <
          static_cast<uint32_t>(ImageOrientationEnum::kMinValue) ||
      wire.orientation >
          static_cast<uint32_t>(ImageOrientationEnum::kMaxValue)) {
    return nullptr;
  }
  sk_sp<SkColorSpace> color_space;
  if (!wire.color_space.empty()) {
    color_space = SkColorSpace::Deserialize(wire.color_space.data(),
                                            wire.color_space.size());
    if (!color_space || !ValidColorSpace(*color_space)) {
      return nullptr;
    }
    auto canonical = color_space->serialize();
    if (!canonical || canonical->size() != wire.color_space.size() ||
        UNSAFE_TODO(std::memcmp(canonical->data(), wire.color_space.data(),
                                canonical->size())) != 0) {
      return nullptr;
    }
  }
  const auto info = SkImageInfo::Make(
      wire.width, wire.height, static_cast<SkColorType>(wire.color_type),
      static_cast<SkAlphaType>(wire.alpha_type), std::move(color_space));
  if (!Supported(info) || wire.pixel_data.size() != info.computeMinByteSize()) {
    return nullptr;
  }
  SkBitmap owned;
  if (!owned.tryAllocPixels(info, info.minRowBytes())) {
    return nullptr;
  }
  UNSAFE_TODO(std::memcpy(owned.getPixels(), wire.pixel_data.data(),
                          wire.pixel_data.size()));
  owned.setImmutable();
  auto result = UnacceleratedStaticBitmapImage::Create(
      owned.asImage(), static_cast<ImageOrientationEnum>(wire.orientation),
      wire.hdr_metadata);
  if (result) {
    result->SetOriginClean(true);
    result->SetAccountCanvasOrigin(wire.origin);
  }
  return result;
}
}  // namespace blink
